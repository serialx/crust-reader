use super::*;
use crate::app::koreader_view::replay::Bands;
pub(in crate::app) use crate::app::koreader_view::replay::Use;
use crate::app::koreader_view::{xp_ui_koreader_view, View};
use xp_ui::{
    ffi::{Buffer, SceneView},
    runtime::Publication,
};

#[repr(C)]
pub(super) struct Labels {
    fallback: [u8; 32],
    remote: [u8; 64],
    local: [u8; 64],
    device: [u8; 80],
}
// Access under the render lock. Only result text is resolved again on replay.
pub(super) struct Painting {
    phase: u8,
    status: *const c_char,
    chapter: *const c_char,
    labels: Labels,
}
impl ManualSync {
    unsafe fn body(&self) -> i32 {
        self.app.resources.line_height((XP_READER_SYNC.body_font)())
    }
    pub(super) unsafe fn initialize(&self) -> bool {
        let progress = self.screen == Screen::Progress;
        if !(*self.commands.get()).reserve(if progress { 32 } else { 6 }) {
            return false;
        }
        crate::app::reader_layout::manual(None, self.body(), progress);
        true
    }
    unsafe fn chapter(&self, book: NonNull<c_void>) -> Text {
        let spine = self.remote.get().spine;
        if let Some(toc) = queries::toc_for_spine(book.as_ptr(), spine).filter(|&i| i >= 0) {
            return queries::chapter_toc(book.as_ptr(), toc)
                .map(|row| row.title)
                .unwrap_or_default();
        }
        let mut result = Text::default();
        let mut digits = [0u8; 11];
        let mut n = spine.wrapping_add(1);
        let mut at = digits.len();
        loop {
            at -= 1;
            digits[at] = b'0' + (n % 10).unsigned_abs() as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        if spine < -1 {
            at -= 1;
            digits[at] = b'-'
        }
        let _ = result.assign_parts(&[
            core::ffi::CStr::from_ptr(self.tr(STR_SECTION_PREFIX)).to_bytes(),
            &digits[at..],
        ]);
        result
    }
    unsafe fn present(
        &self,
        bands: Io,
        scene: &mut SceneView,
        state: *const State,
        layout: *const Layout,
        buffer: *const Buffer,
    ) -> bool {
        let view = View {
            owner: self.raw(),
            text,
            publish,
            icons: XP_READER_SYNC.icons,
            bands,
            language: (self.app.resources.language)(),
        };
        xp_ui_koreader_view(state, layout, buffer, scene, &view) != 0
    }
    pub(in crate::app) fn render(&self) {
        unsafe {
            (XP_READER_SYNC.forget)(self.raw());
            let mut bands = false;
            if !self.draw(&mut bands) {
                self.model.with(|m| {
                    if bands && cfg!(feature = "band-only") {
                        m.gate.reject_until_input()
                    } else {
                        m.gate.reject()
                    }
                    m.count = 0;
                    m.state.touch_armed = 0;
                })
            }
        }
    }
    #[inline(never)]
    unsafe fn draw(&self, band_path: &mut bool) -> bool {
        let active = (XP_READER_SYNC.bands)();
        let mut binding = Bands::new(
            self.raw(),
            xp_manual_sync_replay,
            (*self.commands.get()).capacity(),
            self.hits.get().cast(),
            false,
        );
        let bands = binding.raw();
        *band_path = active;
        metrics(self.app, active, || {
            let (state, status, next, book) =
                self.model.with(|m| (m.state, m.status, m.next, m.book));
            let paint = &mut *self.paint.get();
            paint.phase = state.phase;
            paint.status = status;
            let mut chapter = Text::default();
            if state.phase == Phase::Result as u8 {
                let Some(book) = book else { return false };
                chapter = self.chapter(book);
                let formats = [
                    STR_SECTION_PREFIX,
                    STR_PAGE_OVERALL_FORMAT,
                    STR_PAGE_TOTAL_OVERALL_FORMAT,
                    STR_DEVICE_FROM_FORMAT,
                ]
                .map(|key| self.tr(key));
                let result = self.selected();
                let device = result.device.bytes();
                (XP_READER_SYNC.format)(
                    &mut paint.labels,
                    if device.is_empty() {
                        core::ptr::null()
                    } else {
                        device.as_ptr().cast()
                    },
                    result.percentage,
                    formats.as_ptr(),
                    &self.local,
                    &self.remote.get(),
                    self.pct,
                );
            }
            paint.chapter = chapter.wire().data.cast();
            if !(*self.commands.get()).present() && !self.initialize() {
                return false;
            }
            let mut layout = Layout::default();
            crate::app::reader_layout::manual(
                Some(&mut layout),
                self.body(),
                self.screen == Screen::Progress,
            );
            layout.body_height = self.app.resources.line_height(layout.list.font) as i16;
            layout.small_height = self.app.resources.line_height(layout.small_font) as i16;
            layout.fixed_height = self.app.resources.line_height(layout.fixed_font) as i16;
            layout.has_device = u8::from(paint.labels.device[0] != 0);
            let buffer = Buffer {
                commands: (*self.commands.get()).pointer(),
                hits: self.hits.get().cast::<Interaction>().add(next * 2),
                command_capacity: (*self.commands.get()).capacity(),
                hit_capacity: 2,
            };
            let mut scene = core::mem::zeroed();
            self.present(
                if active { bands } else { ptr::null_mut() },
                &mut scene,
                &state,
                &layout,
                &buffer,
            )
        })
    }
    pub(in crate::app) fn input(&self, mut input: Input) {
        let (effect, retry, touch, rejected) = self.model.with(|m| {
            if m.gate.needs_input() {
                let a = m.gate.input(&input);
                if m.gate.failed() {
                    let back = Input {
                        pressed: input.pressed & model::BACK,
                        released: input.released & model::BACK,
                        now_ms: input.now_ms,
                        ..Input::default()
                    };
                    return (Some(m.state.update(&back)), a.retry, false, true);
                }
                if a.consume {
                    return (None, a.retry, false, false);
                }
            }
            if !m.state.interest(input.now_ms).due(&input) {
                return (None, false, false, false);
            }
            if m.count != 0
                && input.touch_flags
                    & (model::TOUCH_PRESSED | model::TOUCH_RELEASED | model::TOUCH_HELD)
                    != 0
            {
                let mut view: SceneView = unsafe { core::mem::zeroed() };
                view.generation = 1;
                view.interaction_count = m.count;
                view.interactions =
                    unsafe { self.hits.get().cast::<Interaction>().add((m.next ^ 1) * 2) };
                let mut hit = Interaction::default();
                if unsafe {
                    xp_ui::ffi::xp_ui_hit(&view, input.touch_x, input.touch_y, 1, &mut hit)
                } != 0
                {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            let e = m.state.update(&input);
            let touch = input.action != 0
                && input.touch_flags & model::TOUCH_RELEASED != 0
                && e.kind == EffectKind::Activate as u8;
            (Some(e), false, touch, false)
        });
        if retry {
            self.app.request(false)
        }
        let Some(effect) = effect else { return };
        if !rejected && self.model.with(|m| m.gate.failed()) {
            self.app.request(false);
            return;
        }
        if touch {
            unsafe { (self.app.runtime.touch_feedback)(0) }
        } else if effect.invalidate != 0 {
            self.app.request(false)
        }
        if effect.kind == EffectKind::Cancel as u8 {
            self.return_reader()
        }
        if effect.kind == EffectKind::Activate as u8 {
            if self.screen != Screen::Progress {
                return self.finish_auth();
            }
            self.activate(effect.value);
            if touch {
                self.app.request(false)
            }
            if self.model.with(|m| {
                if m.state.pending_back != 0 {
                    m.state.update(&Input::default());
                    true
                } else {
                    false
                }
            }) {
                self.return_reader()
            }
        }
    }
    #[inline(never)]
    fn activate(&self, value: i32) {
        if self.running.get() {
            return;
        }
        if value == 0 {
            let Some(book) = self.model.with(|m| m.book) else {
                return;
            };
            self.running.set(true);
            // SAFETY: The model keeps the book open for the result paint.
            let cache = Span::new(unsafe { queries::cache_bytes(book.as_ptr()) });
            let commit = Commit::new(cache, &self.remote.get());
            koreader::saved(self, commit.save(app().expect("active sync child").epub));
            self.running.set(false);
        } else {
            if value == 2 && !self.hashed.get() {
                self.hash(false);
            }
            self.run(true)
        }
    }
}
pub(in crate::app) unsafe fn metrics(
    app: &App,
    active: bool,
    paint: impl FnOnce() -> bool,
) -> bool {
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    {
        let fonts = app.resources.font_owner.get().cast();
        let started = active && crate::ui_plan::files::xp_font_files_begin(fonts);
        let result = paint();
        if started {
            crate::ui_plan::files::xp_font_files_cancel(fonts)
        }
        result
    }
    #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
    {
        let _ = (app, active);
        paint()
    }
}
// The installed receipt belongs to this stable owner, and forget precedes destruction.
#[no_mangle]
unsafe extern "C" fn xp_manual_sync_replay(
    raw: Io,
    take: Use,
    context: Io,
    rows: Io,
    repeat: bool,
) -> bool {
    let live = (XP_READER_SYNC.source)(raw);
    if !Bands::matches(live, raw, xp_manual_sync_replay) {
        return false;
    }
    let owner = &*raw.cast::<ManualSync>();
    let arena = &*owner.commands.get();
    let mut binding = Bands::new(
        raw,
        xp_manual_sync_replay,
        arena.capacity(),
        ptr::null_mut(),
        false,
    );
    let Some(count) = binding.borrow(live, take, context, rows, repeat) else {
        return false;
    };
    let bands = binding.raw();
    let paint = &mut *owner.paint.get();
    let chapter;
    if paint.phase == Phase::Result as u8 {
        let Some(book) = owner.model.with(|m| m.book) else {
            return false;
        };
        chapter = owner.chapter(book);
        paint.chapter = chapter.wire().data.cast();
    }
    metrics(owner.app, !(repeat && !rows.is_null()), || {
        let mut scene: SceneView = core::mem::zeroed();
        scene.commands = (*owner.commands.get()).pointer();
        scene.command_count = count;
        scene.generation = 1;
        let recorded = owner.present(bands, &mut scene, ptr::null(), ptr::null(), ptr::null());
        binding.lend(recorded)
    })
}
unsafe extern "C" fn text(raw: Io, id: u32) -> *const c_char {
    let owner = &*raw.cast::<ManualSync>();
    let p = &*owner.paint.get();
    match id {
        3 => p.status,
        4 => p.chapter,
        5 => p.labels.remote.as_ptr().cast(),
        6 => p.labels.device.as_ptr().cast(),
        7 if owner.chapter.bytes().is_empty() => p.labels.fallback.as_ptr().cast(),
        7 => owner.chapter.wire().data.cast(),
        8 => p.labels.local.as_ptr().cast(),
        _ => ptr::null(),
    }
}
unsafe extern "C" fn publish(raw: Io, scene: *const SceneView) {
    let owner = &*raw.cast::<ManualSync>();
    let phase = (*owner.paint.get()).phase;
    let current = owner.model.with(|m| {
        if m.gate.publish(m.state.phase == phase) == Publication::Current {
            m.count = (*scene).interaction_count;
            m.next ^= 1;
            true
        } else {
            m.count = 0;
            false
        }
    });
    if !current {
        owner.app.request(false)
    }
}
