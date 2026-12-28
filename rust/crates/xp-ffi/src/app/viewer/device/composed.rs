//! A viewer update owns one strip and either a recorded scene, an image or white.
//! Visitors borrow the frame synchronously. Only a recorded scene can be detached.
use super::{
    app,
    bands::{Loan, Popup},
    list::{
        self,
        layered::{self, Strip},
        layers, record, Rows,
    },
    pages::Owned,
    panel::{self, DisplaySource},
    physical, tr, Raw,
};
use crate::{
    app::{
        abi,
        epub::{
            band_geometry::BandGeometry,
            book_owner::log,
            display::{Physical, Query},
            option_popup::layer::ui_font,
        },
        hints, popup,
        scene::overlay,
        stable_owner::allocate,
        text_paint::XP_APP_TEXT_FACTS,
        Box,
    },
    ui_plan::{self, Plan, Recorder},
};
use core::{
    mem::{size_of, MaybeUninit},
    ptr,
};
use xp_core::{
    glyph::GlyphTarget,
    i18n::ids::{STR_BACK, STR_DIR_DOWN, STR_DIR_UP, STR_SELECT},
};
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::{Command, Kind, Rect},
};

enum Base {
    Scene(Box<Plan>),
    Image(Option<Owned>),
}
pub(super) struct Composed(Box<Storage>);
struct Storage {
    frame: Frame,
    // Same allocation as ListBandPresentation on the C3.
    _reserve: [MaybeUninit<u8>; 172 - size_of::<Frame>()],
}
struct Frame {
    installed: Installation,
    base: Base,
    popups: layers::Plans<Box<Plan>>,
    strip: Strip,
    target: GlyphTarget,
    source: MaybeUninit<DisplaySource>,
    generation: u32,
    completed: u16,
    calls: u32,
    inverted: bool,
}
struct Visit<'a> {
    frame: &'a mut Frame,
    shown: Option<&'a mut [Popup; 2]>,
    deferred: bool,
}
struct Installation(bool);
impl Drop for Installation {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: only this owner installed its descriptor under the render token.
            unsafe { panel::detach() };
        }
    }
}

fn note(message: &[u8]) {
    // SAFETY: the render token pins the App log service.
    unsafe { list::log_failure(message) }
}

enum Contents<'a> {
    Confirmation(&'a [*const core::ffi::c_char; 4]),
    Diagnostic(&'a Paint),
}

struct Capture<'a> {
    contents: Contents<'a>,
    footer: MaybeUninit<hints::Recording>,
}

impl Composed {
    /// None paints white. A refusal releases the page too.
    pub(super) fn over(image: Option<Owned>) -> Option<Self> {
        // SAFETY: this branch borrows no scene or callbacks.
        unsafe { Self::prepare(None, image) }
    }

    pub(super) unsafe fn scene(scene: &SceneView, paint: &Paint) -> Option<Self> {
        Self::prepare(Some((scene, Contents::Diagnostic(paint))), None)
    }

    pub(super) unsafe fn confirmation(
        scene: &SceneView,
        labels: &[*const core::ffi::c_char; 4],
    ) -> Option<Self> {
        Self::prepare(Some((scene, Contents::Confirmation(labels))), None)
    }

    #[inline(never)]
    unsafe fn prepare(scene: Option<(&SceneView, Contents)>, image: Option<Owned>) -> Option<Self> {
        // SAFETY: reserve the complete owner before borrowing any source. No panel
        // pointer escapes until the initialized frame is at its final address.
        let mut slot = allocate(|_: *mut MaybeUninit<Storage>| {})?;
        let inverted = panel::inverted();
        if let Some((view, _)) = &scene {
            if app().epub.query(Query::UsesBandPath) == 0
                || view.command_count == 0
                || view.commands.as_ref()?.kind != Kind::Clear as u8
            {
                return None;
            }
        }
        let page = list::target();
        let target = &page.glyphs;
        if target.width != panel::width()
            || target.height != panel::height()
            || target.stride != physical::stride() as i32
            || target.strip != 0
            || target.scanning != 0
            || target.plane != 0
        {
            return None;
        }
        let strip = Strip::new()?;
        let first = scene.is_some();
        let metrics = first.then(|| record::Files::begin(page.fonts));
        let (base, generation) = if let Some((view, contents)) = scene {
            // The owner has no live frame until recording is complete. Borrow its
            // storage for the label scratch, then replace it with the finished frame.
            #[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
            const _: () = assert!(
                size_of::<Capture>() <= size_of::<Storage>()
                    && align_of::<Capture>() <= align_of::<Storage>()
            );
            #[cfg(all(crust_shipping, target_pointer_width = "64"))]
            crate::require_slot::<Capture, Storage>("viewer.capture");
            let capture = slot.as_mut_ptr().cast::<Capture>();
            capture.write(Capture {
                contents,
                footer: MaybeUninit::uninit(),
            });
            let recorder = Recorder {
                context: capture.cast(),
                valid: Some(valid),
                resource: Some(resource),
                preview: ptr::null_mut(),
            };
            let Some((plan, generation)) = list::record(&page, view, &recorder) else {
                drop(metrics);
                note(b"Cannot record list");
                return None;
            };
            (Base::Scene(plan), generation)
        } else {
            (Base::Image(image), record::generation(page.fonts))
        };
        let owner = Self(Box::write(
            slot,
            Storage {
                frame: Frame {
                    base,
                    popups: layers::Plans::None,
                    strip,
                    target: page.glyphs,
                    source: MaybeUninit::uninit(),
                    generation,
                    completed: 0,
                    calls: 0,
                    inverted,
                    installed: Installation(false),
                },
                _reserve: [MaybeUninit::uninit(); 172 - size_of::<Frame>()],
            },
        ));
        let ready = !first || owner.0.frame.first();
        drop(metrics);
        if !ready {
            note(b"Cannot record list");
            return None;
        }
        Some(owner)
    }

    pub(super) unsafe fn show(&mut self) -> bool {
        self.0.frame.install()
    }

    #[inline(never)]
    pub(super) unsafe fn lend(mut self, shown: Option<&mut [Popup; 2]>, loan: Loan) -> bool {
        // SAFETY: the visitor may read rows or request a popup synchronously.
        // Its two labels stay with the caller. Serial delivery moves only plans.
        let mut visit = Visit {
            frame: &mut self.0.frame,
            deferred: shown.is_some(),
            shown,
        };
        if !loan.detached.is_null() {
            if !visit.restore() {
                return false;
            }
            // Keep the original box allocated until the 72-byte detached
            // owner has been admitted, as in releaseDetachedRows.
            let Storage { frame, .. } = *self.0;
            let Base::Scene(plan) = frame.base else {
                return false;
            };
            return layered::detach_viewer(
                plan,
                frame.popups,
                frame.strip,
                frame.target,
                loan.detached,
            );
        }
        let Some(call) = loan.use_rows else {
            return false;
        };
        let mut rows = Rows {
            owner: ptr::from_mut(&mut visit).cast(),
            paint: xp_viewer_paint,
            popup: Some(xp_viewer_popup),
            scratch: ptr::null_mut(),
        };
        call(loan.context, &mut rows);
        true
    }
}

unsafe extern "C" fn valid(raw: Raw, handle: u32, generation: u32) -> bool {
    match (*raw.cast::<Capture>()).contents {
        Contents::Confirmation(_) => generation == 1 && matches!(handle, 1..=4 | 1001),
        Contents::Diagnostic(paint) => paint
            .resource_valid
            .is_some_and(|check| check(paint.context, handle, generation) != 0),
    }
}
unsafe extern "C" fn resource(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let capture = &mut *raw.cast::<Capture>();
    match capture.contents {
        Contents::Confirmation(_) if command.resource == 1001 => {
            let footer = hints::Recording::sample(&mut capture.footer, clip, || {
                [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN].map(tr)
            });
            footer.paint(app().resources, plan.cast());
        }
        Contents::Confirmation(labels) => {
            let text = core::ffi::CStr::from_ptr(labels[command.resource as usize - 1]);
            list::leaves::scoped(plan, Some(&clip), || {
                app().resources.draw_text(
                    command,
                    clip,
                    abi::Text::from_terminated(text.to_bytes_with_nul()),
                )
            });
        }
        Contents::Diagnostic(paint) => {
            let Some(draw) = paint.resource else {
                return false;
            };
            list::leaves::scoped(plan, Some(&clip), || {
                draw(paint.context, ptr::null(), command, clip)
            });
        }
    }
    ui_plan::xp_ui_plan_ready(&*plan)
}

impl Frame {
    #[inline(never)]
    unsafe fn paint(&self, out: *mut u8, first: i32, rows: i32) -> bool {
        if out.is_null()
            || first < 0
            || rows <= 0
            || rows > self.target.height
            || first > self.target.height - rows
        {
            return false;
        }
        let band = GlyphTarget {
            buffer: out,
            buffer_len: (rows * self.target.stride) as u32,
            origin_y: first,
            rows,
            strip: 1,
            ..ptr::read(&self.target)
        };
        match &self.base {
            Base::Image(Some(page)) => {
                page.paint(&band);
            }
            Base::Image(None) => out.write_bytes(255, band.buffer_len as usize),
            Base::Scene(plan) => {
                if !ui_plan::xp_ui_plan_replay(plan, &band) {
                    return false;
                }
            }
        }
        self.popups.slots().iter().all(|p| {
            p.as_ref()
                .is_some_and(|plan| ui_plan::xp_ui_plan_replay(plan, &band))
        })
    }
    unsafe fn first(&self) -> bool {
        self.paint(
            self.strip.0.as_ptr(),
            panel::first().into(),
            panel::first_rows().into(),
        )
    }
    #[inline(never)]
    unsafe fn install(&mut self) -> bool {
        let fonts = list::target().fonts;
        if panel::inverted() != self.inverted || record::generation(fonts) != self.generation {
            return false;
        }
        let descriptor = DisplaySource {
            struct_size: size_of::<DisplaySource>() as u32,
            ctx: ptr::from_mut(self).cast(),
            scratch: self.strip.0.as_ptr(),
            capacity: (physical::stride() * 80) as u32,
            rows: 80,
            width: panel::width() as u16,
            paint: Some(xp_viewer_composed_feed),
        };
        self.installed.0 = panel::install(self.source.write(descriptor));
        if self.installed.0 && record::generation(fonts) != self.generation {
            panel::detach();
            self.installed.0 = false;
        }
        self.installed.0
    }
    #[inline(never)]
    unsafe fn capture(&mut self, index: usize, entry: Popup) -> bool {
        let list = match &self.base {
            Base::Scene(plan) => ui_plan::xp_ui_plan_bytes(plan),
            _ => 0,
        };
        let Ok(budget) = self.popups.replace(index, list) else {
            return false;
        };
        let page = list::target();
        let below = record::Below {
            font: ui_font(),
            keep_list: false,
            header: matches!(self.base, Base::Scene(_)).then_some(c"0"),
        };
        let Ok(plan) = record::popup(
            &page,
            budget,
            &below,
            &mut self.generation,
            &mut false,
            note,
            &mut |plan| popup::label(app(), entry.message, entry.progress, plan),
        ) else {
            return false;
        };
        self.popups.slots_mut()[index] = Some(plan);
        true
    }
}

impl Visit<'_> {
    unsafe fn restore(&mut self) -> bool {
        if !core::mem::take(&mut self.deferred) {
            return true;
        }
        if let Some(shown) = &self.shown {
            for (i, popup) in shown.iter().enumerate() {
                if popup.kind == 0 {
                    break;
                }
                if !self.frame.capture(i, *popup) {
                    return false;
                }
            }
        }
        true
    }

    unsafe fn propose(&self, request: &overlay::Request) -> Option<(usize, Popup)> {
        let shown = self.shown.as_ref()?;
        if !request.options.is_null() {
            return None;
        }
        let count = if self.deferred {
            shown.iter().take_while(|p| p.kind != 0).count()
        } else {
            self.frame.popups.slots().len()
        };
        if !request.message.is_null() {
            return (count < 2).then_some((
                count,
                Popup {
                    message: request.message,
                    progress: i16::MIN,
                    kind: 1,
                },
            ));
        }
        let index = count.checked_sub(1)?;
        let mut previous = shown[index];
        let value = i16::try_from(request.progress).ok()?;
        if previous.kind != 1 || value == i16::MIN || value < previous.progress {
            return None;
        }
        let bounds = record::measured(list::target().fonts, ui_font(), || {
            overlay::bounds(app(), previous.message)
        });
        if &bounds != request.bounds.as_ref()? {
            return None;
        }
        previous.progress = value;
        Some((index, previous))
    }

    #[inline(never)]
    unsafe fn submit(&mut self, request: &overlay::Request) -> bool {
        let Some((index, next)) = self.propose(request) else {
            return false;
        };
        if index == 0 {
            self.deferred = false;
        } else if !self.restore() {
            return false;
        }
        let frame = &mut self.frame;
        if !frame.capture(index, next) || !frame.first() || !frame.install() {
            return false;
        }
        (request.refresh)(list::target().native);
        if i32::from(frame.completed) == frame.target.height
            && (XP_APP_TEXT_FACTS.flash)(next.message)
        {
            if let Some(shown) = &mut self.shown {
                shown[index] = next;
            }
        }
        log::with_tail(
            app().epub,
            2,
            b"FBF",
            format_args!("Action popup bands={}", frame.calls),
            &[],
        );
        true
    }
}

// SAFETY: the display and visitor loans above are synchronous and mutually exclusive.
#[no_mangle]
unsafe extern "C" fn xp_viewer_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    let visit = &mut *raw.cast::<Visit<'_>>();
    visit.restore() && visit.frame.paint(out, first, count)
}
#[no_mangle]
unsafe extern "C" fn xp_viewer_popup(raw: Raw, request: *const core::ffi::c_void) -> bool {
    (*raw.cast::<Visit<'_>>()).submit(&*request.cast())
}
#[no_mangle]
unsafe extern "C" fn xp_viewer_composed_feed(raw: Raw, out: *mut u8, y: u16, n: u16) -> u32 {
    let frame = &mut *raw.cast::<Frame>();
    let g = BandGeometry::current();
    let (first, rows) = (usize::from(y), usize::from(n));
    if out != frame.strip.0.as_ptr()
        || !(1..=80).contains(&rows)
        || first + rows > g.height
        || (if frame.calls == 0 {
            first != g.first() || rows != g.first_rows()
        } else {
            !frame.paint(out, y.into(), n.into())
        })
    {
        if !panel::x4() || app().epub.query(Query::IsUc8279) == 0 {
            panel::abandon();
        }
        return 1;
    }
    if usize::from(frame.completed)
        == if g.first() == 0 {
            first
        } else {
            g.height - first - rows
        }
    {
        frame.completed += n;
    }
    if frame.inverted {
        layers::invert(out, rows * g.stride);
    }
    frame.calls += 1;
    0
}
