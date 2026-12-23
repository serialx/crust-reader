use super::page_view::View;
use super::{abi, app_abi, EpubSession, ResourceAccess};
use crate::app::clippings::{record::Record, AddResult};
use core::mem::MaybeUninit;

const PAGE_LINE: u8 = 1;
const UNDERLINE: u8 = 4;
const EM_SPACE: &[u8] = b"\xe2\x80\x83";
const EM_SPACE_C: &[u8] = b"\xe2\x80\x83\0";

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

struct ClipPage<'a, 'b> {
    owner: &'a EpubSession,
    access: &'a ResourceAccess<'b>,
    page: View<'a>,
}

impl ClipPage<'_, '_> {
    fn elements(&self) -> u16 {
        self.page.info(self.owner.leaves).elements
    }
    fn element(&self, index: u16) -> abi::XpEpubElement {
        self.page.element(index)
    }
    fn word(&self, element: u16, index: u16) -> abi::XpEpubWord {
        self.page.word(element, index)
    }
    fn word_font(&self, element: u16, index: u16, base: i32) -> i32 {
        self.page.word_font(
            self.owner.leaves,
            self.owner.resources.font_owner,
            element,
            index,
            base,
        )
    }

    fn width(&self, word: &abi::XpEpubWord, font: i32) -> i32 {
        unsafe {
            self.owner.leaves.font_text_advance(
                self.owner.resources.font_owner,
                word.text,
                font,
                word.style & !UNDERLINE,
                word.character_spacing,
            )
        }
    }

    // Keep the lazy Page metric inputs explicit and in their physical query order.
    #[allow(clippy::too_many_arguments)]
    fn rect(
        &self,
        element: u16,
        line: &abi::XpEpubElement,
        index: u16,
        word: &abi::XpEpubWord,
        base: i32,
        top: i32,
        left: i32,
        word_width: i32,
    ) -> Rect {
        let font = self.word_font(element, index, base);
        let text = unsafe { word.text.bytes() }.unwrap_or_default();
        let skip = if text.starts_with(EM_SPACE) {
            unsafe {
                self.owner.leaves.font_text_advance(
                    self.owner.resources.font_owner,
                    app_abi::Text::from_terminated(EM_SPACE_C),
                    font,
                    word.style & !UNDERLINE,
                    0,
                )
            }
        } else {
            0
        };
        let mut width = word_width.wrapping_sub(skip);
        if u32::from(index) + 1 < u32::from(line.words) {
            let next = self.word(element, index + 1).x;
            if next > word.x {
                width = width.min(next.wrapping_sub(word.x).wrapping_sub(skip));
            }
        }
        let line_font = self.page.line_font(
            self.owner.leaves,
            self.owner.resources.font_owner,
            element,
            base,
        );
        let x = left
            .wrapping_add(line.x)
            .wrapping_add(word.x)
            .wrapping_add(skip);
        let ruby = self.page.ruby_shift(
            self.owner.leaves,
            self.owner.resources.font_owner,
            element,
            line_font,
        );
        let offset = self.page.word_y_offset(
            self.owner.leaves,
            self.owner.resources.font_owner,
            element,
            index,
            base,
        );
        let y = top
            .wrapping_add(line.y)
            .wrapping_add(ruby)
            .wrapping_add(offset);
        let height = unsafe { self.owner.resources.line_height(font) };
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn fill(&self, rect: Rect) {
        use super::render_resources::physical::Query as PhysicalQuery;
        // Only the A4 needs a separate highlight mask for each gray plane.
        let mode = if self.owner.render_is_a4(self.access) {
            self.owner.physical_query(self.access, PhysicalQuery::Mode)
        } else {
            0
        };
        if mode == 2 {
            let mut y = rect.y.wrapping_add(rect.y & 1);
            while y < rect.y.wrapping_add(rect.height) {
                let mut x = rect.x.wrapping_add(rect.x & 1);
                while x < rect.x.wrapping_add(rect.width) {
                    unsafe { (self.owner.leaves.paint_pixel)(x, y) };
                    x = x.wrapping_add(2);
                }
                y = y.wrapping_add(2);
            }
        } else if mode == 0 {
            #[cfg(feature = "app-test")]
            unsafe {
                (self.owner.leaves.paint_dither)(rect.x, rect.y, rect.width, rect.height)
            };
            #[cfg(not(feature = "app-test"))]
            unsafe {
                // The renderer owns the active plan for this synchronous paint.
                #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
                let plan = {
                    extern "C" {
                        fn xp_native_dictionary_recording() -> *mut core::ffi::c_void;
                    }
                    xp_native_dictionary_recording()
                };
                #[cfg(not(all(feature = "display-uc8253", not(feature = "reader-strips"))))]
                let plan = core::ptr::null_mut();
                shade(rect, plan);
            }
        }
    }
}

// The caller holds the render lock. Borrow only the current strip or framebuffer
// for this fill, and record geometry before considering scan state or pixel access.
#[cfg(any(not(feature = "app-test"), feature = "display-uc8253"))]
#[inline(never)]
unsafe fn shade(rect: Rect, _plan: *mut core::ffi::c_void) {
    use crate::page_render::direct::xp_native_render_target;
    use xp_core::glyph::Surface;

    let mut target = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let target = target.assume_init_ref();
    let g = &target.glyphs;
    #[cfg(feature = "display-uc8253")]
    if let Some(plan) = _plan.cast::<crate::ui_plan::Plan>().as_mut() {
        use xp_ui::scene::{Command, Kind};
        let command = match (
            rect.x.try_into(),
            rect.y.try_into(),
            rect.width.try_into(),
            rect.height.try_into(),
        ) {
            (Ok(x), Ok(y), Ok(w), Ok(h)) => Command {
                kind: Kind::Fill as u8,
                rect: xp_ui::scene::Rect { x, y, w, h },
                paint: 2,
                corners: 15,
                ..Command::default()
            },
            // As in recordShape, let the plan discard an empty clip before rejecting overflow.
            _ => Command {
                kind: u8::MAX,
                ..Command::default()
            },
        };
        crate::ui_plan::xp_ui_plan_shape(plan, &command, g.clip, g.orientation);
        return;
    }
    if rect.width <= 0
        || rect.height <= 0
        || g.buffer.is_null()
        || (cfg!(feature = "band-only") && g.strip == 0)
        || (cache && crate::font_runtime::scanning(target.fonts) != 0)
    {
        return;
    }
    let bytes = core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
    if let Some(mut surface) = Surface::new(g, bytes) {
        surface.shade(rect.x, rect.y, rect.width, rect.height);
    }
}

#[cfg(all(feature = "app-test", feature = "display-uc8253"))]
#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_shade(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    plan: *mut core::ffi::c_void,
) {
    shade(
        Rect {
            x,
            y,
            width,
            height,
        },
        plan,
    );
}

fn visible(word: &abi::XpEpubWord) -> bool {
    unsafe { word.text.bytes() }
        .unwrap_or_default()
        .iter()
        .take_while(|&&byte| byte != 0)
        .any(|&byte| byte > b' ')
}

impl EpubSession {
    pub(super) fn clipping_layout_signature(&self) -> u32 {
        let (width, height) = self.model(|state| state.viewport);
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.clipping_hooks {
            return unsafe { (hooks.signature)(hooks.context, width, height) };
        }
        let mut spec = MaybeUninit::<abi::XpEpubRenderSpec>::uninit();
        unsafe {
            self.leaves.settings_render_spec(
                self.resources.font_owner,
                width,
                height,
                spec.as_mut_ptr(),
            )
        };
        let spec = unsafe { spec.assume_init() };
        let fields = [
            spec.font as u32,
            0,
            u32::from(spec.paragraph_spacing),
            u32::from(spec.character_spacing as u8),
            u32::from(spec.word_spacing_percent),
            u32::from(spec.alignment),
            u32::from(spec.width),
            u32::from(spec.height),
            u32::from(spec.hyphenation),
            u32::from(spec.embedded_style),
            u32::from(spec.layout_images()),
            u32::from(spec.focus_reading),
            u32::from(spec.publisher_fonts),
        ];
        unsafe { crate::book_policy::xp_book_layout_signature(&fields, spec.compression) }
    }

    pub(super) fn has_clippings(&self) -> bool {
        let nonempty = self.clipping_count() != 0;
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.clipping_hooks {
            unsafe { (hooks.nonempty)(hooks.context, u8::from(nonempty)) };
        }
        nonempty
    }

    pub(super) fn clipping_store(&self) -> Option<&crate::app::clippings_facade::ClippingService> {
        #[cfg(feature = "app-test")]
        if self.clipping_fixture.enabled.get() {
            return Some(&self.clipping_fixture.service);
        }
        crate::app::app().map(|app| &app.clippings)
    }

    pub(super) fn clipping_count(&self) -> u32 {
        let count = self
            .clipping_store()
            .and_then(|service| service.read(|store| store.count() as u32))
            .unwrap_or(0);
        #[cfg(feature = "app-test")]
        if let Some(observer) = self.clipping_fixture.count_observer.get() {
            unsafe { observer(count) };
        }
        count
    }

    fn clipping_row(&self, index: u32) -> Record {
        let row = self
            .clipping_store()
            .and_then(|service| service.read(|store| store.row(index as usize).copied()))
            .flatten()
            .unwrap_or_default();
        #[cfg(feature = "app-test")]
        if let Some(observer) = self.clipping_fixture.row_observer.get() {
            unsafe { observer(index, &row) };
        }
        row
    }

    pub(super) fn remove_clipping(&self, index: u32) -> bool {
        let Some(mut operation) = self.clipping_store().and_then(|store| store.operation()) else {
            return false;
        };
        if !operation.read(|store| store.queue_remove(index as usize)) {
            return false;
        }
        let pending = {
            let _access = self.lock_resources();
            operation.update(|store| store.prepare_remove(index as usize))
        };
        let Ok(written) =
            pending.and_then(|pending| operation.read(|store| store.persist(pending, None)))
        else {
            return false;
        };
        let _access = self.lock_resources();
        operation.update(|store| store.publish_clean(written));
        true
    }

    #[inline(never)]
    pub(super) fn insert_clipping(
        &self,
        record: Record,
        chapter: app_abi::Text,
        text: app_abi::XpAppNativeText,
    ) -> AddResult {
        let result = (|| {
            let chapter = unsafe { chapter.bytes() }.unwrap_or_default();
            let text = unsafe { text.bytes.bytes() }.unwrap_or_default();
            let Some(mut operation) = self.clipping_store().and_then(|store| store.operation())
            else {
                return AddResult::SaveFailed;
            };
            let pending = {
                let _access = self.lock_resources();
                operation.update(|store| store.prepare_add(record, chapter, text))
            };
            let pending = match pending {
                Ok(pending) => pending,
                Err(result) => return result,
            };
            let Ok(written) = operation.read(|store| store.persist(pending, Some(text))) else {
                return AddResult::SaveFailed;
            };
            let _access = self.lock_resources();
            operation.update(|store| store.publish_clean(written));
            AddResult::Added
        })();
        #[cfg(feature = "app-test")]
        self.clipping_fixture
            .inserted(&record, chapter, text, result as u8);
        result
    }

    fn find_clipping(
        &self,
        word: u16,
        start: u32,
        end: u32,
        page: u16,
        signature: u32,
        spine: u16,
        count: u16,
    ) -> Option<u32> {
        let mut index = 0;
        while index < self.clipping_count() {
            let row = self.clipping_row(index);
            let matched = if row.spine != spine {
                false
            } else if row.start_offset != u32::MAX && row.end_offset != u32::MAX {
                start != u32::MAX && end > row.start_offset && start < row.end_offset
            } else {
                row.page_count == count
                    && row.signature != 0
                    && signature != 0
                    && row.signature == signature
                    && page >= row.start_page
                    && page <= row.end_page
                    && (page != row.start_page || word >= row.start_word)
                    && (page != row.end_page || word <= row.end_word)
            };
            if matched {
                return Some(index);
            }
            index += 1;
        }
        None
    }

    // The point lookup runs after load_page. Keep its temporaries off the page read stack.
    #[inline(never)]
    pub(super) fn clipping_at_point(
        &self,
        access: &ResourceAccess<'_>,
        page: View<'_>,
        x: i32,
        y: i32,
    ) -> i32 {
        self.check_resources(access);
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.child_hooks {
            return unsafe { (hooks.hit)(hooks.context, page.fixture_pointer(), x, y) };
        }
        let page = ClipPage {
            owner: self,
            access,
            page,
        };
        let mut margins = [0; 4];
        unsafe { (self.leaves.render_margins)(margins.as_mut_ptr()) };
        let font = self.settings(true).font;
        let signature = self.clipping_layout_signature();
        let mut ordinal = 0u16;
        for element in 0..page.elements() {
            let line = page.element(element);
            if line.tag != PAGE_LINE || line.valid == 0 {
                continue;
            }
            for index in 0..line.words {
                let word = page.word(element, index);
                if !visible(&word) {
                    continue;
                }
                let word_font = page.word_font(element, index, font);
                let width = page.width(&word, word_font);
                if width <= 0 {
                    continue;
                }
                let current = ordinal;
                ordinal = ordinal.wrapping_add(1);
                let margin = i32::from(self.settings(false).screen_margin);
                let rect = page.rect(
                    element,
                    &line,
                    index,
                    &word,
                    font,
                    margins[0].wrapping_add(margin),
                    margins[3].wrapping_add(margin),
                    width,
                );
                if x < rect.x
                    || x >= rect.x.wrapping_add(rect.width)
                    || y < rect.y
                    || y >= rect.y.wrapping_add(rect.height)
                {
                    continue;
                }
                let (active, spine, count) = self.model(|s| {
                    (
                        s.current.page as u16,
                        s.current.spine as u16,
                        s.facts.section.map_or(0, |f| f.pages),
                    )
                });
                if let Some(found) = self.find_clipping(
                    current,
                    word.source_start,
                    word.source_end,
                    active,
                    signature,
                    spine,
                    count,
                ) {
                    return found as i32;
                }
            }
        }
        -1
    }

    #[inline(never)]
    pub(super) fn draw_clipping_highlights(
        &self,
        access: &ResourceAccess<'_>,
        page: View<'_>,
        font: i32,
        top: i32,
        left: i32,
    ) {
        self.visit_highlights(
            access,
            page,
            font,
            top,
            left,
            None,
            &mut |source, bounds| source.fill(bounds),
        );
    }

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn prepare_highlights(
        &self,
        access: &ResourceAccess<'_>,
        page: View<'_>,
        font: i32,
        top: i32,
        left: i32,
        committed: bool,
    ) -> Option<super::render_resources::Highlights> {
        #[cfg(not(feature = "app-test"))]
        let saved = committed
            .then(|| {
                self.with_recovery(|_, saved| saved.committed_position.zip(saved.committed_clips))
                    .flatten()
            })
            .flatten();
        #[cfg(feature = "app-test")]
        let saved = {
            let _ = committed;
            None
        };
        let mut highlights = super::render_resources::Highlights::default();
        let mut ok = true;
        self.visit_highlights(access, page, font, top, left, saved, &mut |_, rect| {
            ok = ok && highlights.add(rect.x, rect.y, rect.width, rect.height);
        });
        ok.then_some(highlights)
    }

    #[inline(never)]
    fn visit_highlights(
        &self,
        access: &ResourceAccess<'_>,
        view: View<'_>,
        font: i32,
        top: i32,
        left: i32,
        saved: Option<(super::state::Position, (u16, u32))>,
        fill: &mut dyn FnMut(&ClipPage<'_, '_>, Rect),
    ) {
        if (saved.is_none() && self.section(access).is_none()) || !self.has_clippings() {
            return;
        }
        let (pos, count) = saved
            .map(|(pos, (count, _))| (pos, count))
            .unwrap_or_else(|| self.model(|s| (s.current, s.facts.section.map_or(0, |f| f.pages))));
        let active = pos.page;
        if active < 0 || active >= i32::from(count) {
            return;
        }
        let mut chapter = 0u32;
        let mut index = 0;
        while index < self.clipping_count() {
            if i32::from(self.clipping_row(index).spine) == pos.spine {
                chapter += 1;
            }
            index += 1;
        }
        if chapter == 0 {
            return;
        }
        let started = unsafe { (self.runtime.now_ms)() };
        let signature = saved.map_or_else(
            || self.clipping_layout_signature(),
            |(_, (_, signature))| signature,
        );
        let page = ClipPage {
            owner: self,
            access,
            page: view,
        };
        let mut highlighted = 0u32;
        let mut ordinal = 0u16;
        for element in 0..page.elements() {
            let line = page.element(element);
            if line.tag != PAGE_LINE || line.valid == 0 {
                continue;
            }
            let mut previous: Option<(i32, i32)> = None;
            for index in 0..line.words {
                let word = page.word(element, index);
                if !visible(&word) {
                    continue;
                }
                let word_font = page.word_font(element, index, font);
                let width = page.width(&word, word_font);
                if width <= 0 {
                    continue;
                }
                let current = ordinal;
                ordinal = ordinal.wrapping_add(1);
                if self
                    .find_clipping(
                        current,
                        word.source_start,
                        word.source_end,
                        active as u16,
                        signature,
                        pos.spine as u16,
                        count,
                    )
                    .is_none()
                {
                    previous = None;
                    continue;
                }
                let rect = page.rect(element, &line, index, &word, font, top, left, width);
                if rect.width <= 0 {
                    previous = None;
                    continue;
                }
                let right = rect.x.wrapping_add(rect.width);
                if let Some((x, width)) = previous {
                    let previous_right = x.wrapping_add(width);
                    let bridge = if previous_right < rect.x {
                        Some((previous_right, rect.x.wrapping_sub(previous_right)))
                    } else if right < x {
                        Some((right, x.wrapping_sub(right)))
                    } else {
                        None
                    };
                    if let Some((x, width)) = bridge {
                        let height = unsafe { self.resources.line_height(font) };
                        fill(
                            &page,
                            Rect {
                                x,
                                y: rect.y,
                                width,
                                height,
                            },
                        );
                    }
                }
                let height = unsafe { self.resources.line_height(font) };
                fill(&page, Rect { height, ..rect });
                previous = Some((rect.x, rect.width));
                highlighted += 1;
            }
        }
        if unsafe { (self.leaves.log_enabled)(0) } != 0 {
            let elapsed = unsafe { (self.runtime.now_ms)() }.wrapping_sub(started);
            self.log_clipping(chapter, highlighted, elapsed);
        }
    }

    #[inline(never)]
    fn log_clipping(&self, chapter: u32, highlighted: u32, elapsed: u32) {
        // The longest message is 86 bytes, including three ten-digit values.
        let mut text = RenderLog {
            bytes: [0; 96],
            len: 0,
        };
        text.append(b"Highlight pass: chapter_clips=");
        text.number(chapter);
        text.append(b" highlighted_words=");
        text.number(highlighted);
        text.append(b" time=");
        text.number(elapsed);
        text.append(b"ms");
        unsafe {
            (self.leaves.log)(
                0,
                app_abi::Text::from_bytes(b"CLIP"),
                app_abi::Text::from_bytes(&text.bytes[..text.len]),
            )
        };
    }
}

struct RenderLog {
    bytes: [u8; 96],
    len: usize,
}
impl RenderLog {
    fn append(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
    fn number(&mut self, value: u32) {
        let mut divisor = 1_000_000_000;
        while divisor > 1 && value < divisor {
            divisor /= 10;
        }
        loop {
            self.bytes[self.len] = b'0' + ((value / divisor) % 10) as u8;
            self.len += 1;
            if divisor == 1 {
                break;
            }
            divisor /= 10;
        }
    }
}
