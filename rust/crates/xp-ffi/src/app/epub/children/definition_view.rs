#![allow(unsafe_code)]
use super::{definition_owned::DefinitionSession, selection_scene};
use crate::app::{
    abi,
    epub::{abi::XpEpubLeaves, render_resources::FontScan},
};
use core::{cell::Cell, ffi::c_void};
use xp_core::{glyph::GlyphTarget, i18n::ids::*};
use xp_ui::{
    dictionary::{definition, popup, view},
    ffi::Paint,
    model::Metrics,
    scene::{Arena, Command, Error, Rect, Refresh},
};

pub(super) struct Drawing<'a> {
    pub(super) owner: &'a DefinitionSession,
    services: &'a abi::Resources,
    pub(super) leaves: &'a XpEpubLeaves,
    pub(super) message: abi::Text,
    state: &'a definition::State,
    layout: &'a definition::Layout,
    prewarm: &'a Cell<FontScan>,
    started: Cell<bool>,
}
impl Drawing<'_> {
    pub(super) fn paint(&mut self, commands: &[Command]) -> Result<(), Error> {
        let paint = Paint {
            context: (self as *mut Self).cast(),
            clear: None,
            text: None,
            resource_valid: Some(Self::valid),
            resource: Some(Self::draw),
        };
        let result = selection_scene::paint(self.services, commands, &paint);
        if result.is_err() {
            unsafe {
                self.leaves.log_line(
                    1,
                    abi::Text::from_bytes(b"RUI"),
                    abi::Text::from_bytes(b"Invalid scene in DictionaryDefinition"),
                )
            };
        }
        result
    }
    // Borrow only for this pass. Font prewarming can change the live render target.
    #[inline(never)]
    unsafe fn body(&self, command: &Command, clip: Rect, page: i32) {
        let fonts = self.services.font_owner;
        let settings = self.leaves.settings(fonts, true);
        let font = settings.font;
        let payload = self.owner.payload.get();
        let arena = (self.owner.physical.page_bytes)(payload, page);
        if let Some(bytes) = arena.bytes().filter(|b| !b.is_empty()) {
            super::super::page_view::View::Arena(bytes).paint(
                self.leaves,
                font,
                command.rect.x.into(),
                command.rect.y.into(),
            );
            return;
        }
        #[cfg(not(feature = "app-test"))]
        {
            use xp_core::textm::{self, native::Engine};
            let view = (self.owner.physical.selection_view)(payload);
            let engine = Engine::new(crate::font_registry::xp_font_registry_provider(fonts.get()));
            let compression = crate::settings::xp_setting_line_compression(
                settings.font_family.len != 0,
                settings.line_spacing,
            );
            let height = textm::compressed_line_height(&engine.face(font), compression);
            let line = Command {
                font,
                rect: command.rect,
                ..Default::default()
            };
            plain_rows(view, page, height, line, |line, text| {
                crate::app::text_paint::paint(line, clip, text);
            });
        }
        // Synthetic session payloads have no rows. The payload oracle supplies the spans directly.
        #[cfg(feature = "app-test")]
        let _ = clip;
    }

    extern "C" fn valid(_: *mut c_void, handle: u32, generation: u32) -> u8 {
        u8::from(
            generation == 1
                && matches!(
                    handle,
                    view::FOOTER | view::HEADER | view::BODY | view::MESSAGE
                ),
        )
    }
    unsafe extern "C" fn draw(
        context: *mut c_void,
        _: *const GlyphTarget,
        command: *const Command,
        clip: Rect,
    ) {
        let this = unsafe { &*context.cast::<Self>() };
        let command = unsafe { &*command };
        let state = this.state;
        match command.resource {
            view::HEADER => {
                // A resident display already froze this header with the page.
                let _title = unsafe { (this.owner.physical.headword)(this.owner.payload.get()) };
                #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
                {
                    use crate::app::header;
                    let mut buf = [0; 16];
                    let count =
                        xp_ui::header::passive::page_counter(&mut buf, state.page, state.pages);
                    if count.is_empty() {
                        header::reader(command.rect, _title, false);
                    } else {
                        header::with_right_label(
                            command.rect,
                            _title,
                            abi::Text::from_bytes(count),
                        );
                    }
                }
            }
            view::BODY => {
                this.started.set(unsafe {
                    this.leaves
                        .font_begin(this.prewarm.as_ptr(), this.services.font_owner)
                });
                let body = || unsafe { this.body(command, clip, state.page) };
                body();
                if this.started.get() {
                    unsafe { this.leaves.font_finish(this.prewarm.as_ptr()) };
                }
                body();
            }
            view::FOOTER => footer(this.services, state),
            view::MESSAGE => unsafe { this.services.draw_text(command, clip, this.message) },
            _ => {}
        }
    }
}
// The published slot lends the wrapped spans and their source until the render lock is released.
unsafe fn plain_rows(
    view: super::definition_physical::SelectionView,
    page: i32,
    height: i32,
    mut line: Command,
    mut paint: impl FnMut(&Command, abi::Text),
) -> Option<()> {
    let per_page = usize::try_from(view.per_page).ok()?;
    let first = usize::try_from(page).ok()?.checked_mul(per_page)?;
    if first >= view.count {
        return None;
    }
    let text = view.text.bytes()?;
    let count = per_page.min(view.count - first);
    let rows = core::slice::from_raw_parts(view.lines.add(first), count);
    let top = i32::from(line.rect.y);
    for (i, row) in rows.iter().enumerate() {
        if row.len != 0 {
            let span = text
                .get(row.start as usize..)?
                .get(..usize::from(row.len).min(191))?;
            let bytes = &span[..xp_core::utf8::safe_truncate(span)];
            line.rect.y = (top + i as i32 * height) as i16;
            line.style = row.bold.into();
            paint(&line, abi::Text::from_bytes(bytes));
        }
    }
    Some(())
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// The payload oracle lends the text, rows and callback for this pass.
pub unsafe extern "C" fn xp_app_test_definition_rows(
    view: super::definition_physical::SelectionView,
    page: i32,
    height: i32,
    line: &Command,
    paint: unsafe extern "C" fn(&Command, abi::Text),
) {
    plain_rows(view, page, height, *line, |line, text| paint(line, text));
}

pub(super) fn footer(resources: &abi::Resources, state: &definition::State) {
    let empty = abi::TerminatedText::from_cstr(c"");
    let translate = |id| resources.translation(id);
    let labels = [
        translate(STR_BACK),
        if state.lookup != 0 {
            translate(STR_LOOKUP)
        } else {
            empty
        },
        if state.page > 0 {
            abi::TerminatedText::from_cstr(c"<")
        } else {
            empty
        },
        if state.page + 1 < state.pages {
            abi::TerminatedText::from_cstr(c">")
        } else {
            empty
        },
    ];
    unsafe { resources.draw_footer(&labels) };
}
impl Metrics for Drawing<'_> {
    fn width(&mut self, font: i32, _: &[u8], style: u8) -> i32 {
        unsafe { self.services.text_width(self.message, font, style) }
    }
    fn line_height(&mut self, font: i32) -> i32 {
        unsafe { self.services.line_height(font) }
    }
}
impl Drop for Drawing<'_> {
    fn drop(&mut self) {
        if self.started.get() {
            unsafe { self.leaves.font_end(self.prewarm.as_ptr()) };
        }
    }
}
impl DefinitionSession {
    /// Caller holds RenderLock; prewarm survives both scenes and their refreshes.
    #[inline(never)]
    pub(in crate::app) unsafe fn render(
        &self,
        services: &abi::Resources,
        leaves: &XpEpubLeaves,
    ) -> Result<(), Error> {
        unsafe { self.draw(services, leaves) }
    }
    pub(super) fn publish_scene(&self) {
        self.model.with(|model| {
            model.ready = true;
            model.gate.publish(true);
        });
    }
    fn reject_scene(&self) {
        self.model.with(|model| {
            model.ready = false;
            model.gate.reject();
            model.discard_pending = true;
            model.state.last_repeat = 0;
        });
    }

    #[inline(always)]
    unsafe fn drawing<'a>(
        &'a self,
        services: &'a abi::Resources,
        leaves: &'a XpEpubLeaves,
    ) -> Drawing<'a> {
        self.forget_source();
        let frame = self.frame.get();
        // SAFETY: RenderLock excludes other writers. Callbacks only read this snapshot.
        let state = unsafe { &mut (*frame).state };
        *state = self.model.with(|model| model.state);
        // SAFETY: layout is a separate initialized slot in this locked frame.
        let layout = unsafe { &mut (*frame).layout };
        unsafe { (self.physical.layout)(layout, -1, -1) };
        let message = if state.message_visible != 0 {
            services.translation(state.message).text()
        } else {
            abi::Text::from_bytes(b"")
        };
        Drawing {
            owner: self,
            services,
            leaves,
            message,
            state,
            layout,
            // SAFETY: the scan slot is disjoint and stays locked through Drawing::drop.
            prewarm: Cell::from_mut(unsafe { &mut (*frame).prewarm }),
            started: Cell::new(false),
        }
    }
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    #[inline(never)]
    pub(in crate::app) unsafe fn render_bands(
        &self,
        services: &abi::Resources,
        leaves: &XpEpubLeaves,
    ) -> Option<bool> {
        use super::super::render_resources::physical::{Physical, Query};
        if leaves.query(Query::UsesBandPath) == 0 {
            return None;
        }
        let mut drawing = self.drawing(services, leaves);
        let painted = super::lookup_bands::definition_bands::present(&mut drawing).is_some();
        if !painted {
            self.model.with(|model| {
                model.ready = false;
                model.gate.reject_until_input();
                model.discard_pending = true;
                model.state.last_repeat = 0;
            });
        }
        Some(painted)
    }

    unsafe fn draw(&self, services: &abi::Resources, leaves: &XpEpubLeaves) -> Result<(), Error> {
        let frame = self.frame.get();
        let mut drawing = self.drawing(services, leaves);
        let message = drawing.message;
        // SAFETY: the locked drawing borrows prewarm separately. Its callbacks
        // only read state and never reuse the command arena.
        let commands = unsafe { &mut (*frame).commands };
        let visible = drawing.state.message_visible != 0;
        let result = (|| {
            {
                let mut arena = Arena::new(commands, &mut [], &mut [])?;
                definition::view(drawing.layout, &mut arena)?;
                let scene = arena.finish(Refresh::Fast, 1)?;
                drawing.paint(scene.commands)?;
                if !visible {
                    self.publish_scene();
                    unsafe { (services.refresh)(Refresh::Fast as u8) };
                }
            }
            if visible {
                let mut layout = popup::Layout::default();
                unsafe { (leaves.child_selection_physical.dictionary_popup_layout)(&mut layout) };
                let mut arena = Arena::new(commands, &mut [], &mut [])?;
                popup::view(
                    &layout,
                    unsafe { message.bytes() }.ok_or(Error::Invalid)?,
                    &mut drawing,
                    &mut arena,
                )?;
                let scene = arena.finish(Refresh::Fast, 1)?;
                drawing.paint(scene.commands)?;
                self.publish_scene();
                unsafe { (services.refresh)(Refresh::Fast as u8) };
            }
            Ok(())
        })();
        if result.is_err() {
            self.reject_scene();
        }
        result
    }
}
