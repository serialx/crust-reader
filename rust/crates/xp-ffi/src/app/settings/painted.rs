//! The Settings list owners share the same synchronous view builder.
//! Only the stable PaintedList and command tail survive a prepare. The layout
//! callbacks borrow the frame for this call and are never used for replay.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
pub(in crate::app) mod recorded;
#[cfg(not(feature = "band-only"))]
use super::abi;
use super::{App, NativeHost, NativeMemory, PaintedList};
#[cfg(not(feature = "band-only"))]
use crate::app::scene;
use crate::app::scene::list_host::{bank::Sealed, Rows};
#[cfg(not(feature = "band-only"))]
use core::ffi::{c_void, CStr};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::SceneView,
    model::ListState,
    settings::{
        hits,
        root::{Commands, Host},
        settings_ffi as list, view,
    },
};

pub(in crate::app) struct Frame {
    pub snapshot: ListState,
    pub next: ListState,
    pub hits: hits::Layout,
    layout: view::Layout,
}

pub(in crate::app) struct Prepared {
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    bands: Option<recorded::Upload>,
    refresh: u8,
}

impl Prepared {
    pub unsafe fn finish(self, app: &App, refresh: bool) {
        if refresh && self.refresh != 0 {
            (app.resources.refresh)(self.refresh)
        }
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        if let Some(bands) = self.bands {
            bands.finish()
        }
    }
}

// The status list must keep its replay receipt even when its rows fill
// the entire 32-command scene. The C3 host checks the tail size at build time.
pub(super) fn receipt_slots(kind: u8) -> u16 {
    if cfg!(feature = "display-uc8253") && kind == xp_ui::settings::protocol::STATUS_BAR {
        2
    } else {
        0
    }
}

impl Frame {
    #[inline(never)]
    fn layout_rows(
        &mut self,
        rows: &mut crate::app::scene::list_host::Rows<'_>,
        n: u16,
        arena: &mut Commands<NativeMemory>,
    ) -> Option<SceneView> {
        loop {
            let capacity = arena.capacity();
            if !arena.reserve(capacity) {
                return None;
            }
            let usable = capacity - receipt_slots(self.layout.kind);
            match list::view(
                &self.snapshot,
                &self.layout,
                rows,
                n,
                &mut arena.slice()[..usize::from(usable)],
                &mut self.next,
                &mut self.hits,
            ) {
                Ok(ready) => return Some(ready.scene(arena.pointer())),
                Err(xp_ui::scene::Error::Capacity) if arena.reserve(capacity + 16) => {}
                Err(_) => return None,
            }
        }
    }

    #[inline(never)]
    pub unsafe fn prepare<'a>(
        &mut self,
        app: &'static App,
        mut bank: Sealed<'a, &'a mut PaintedList>,
        arena: &mut Commands<NativeMemory>,
        kind: u8,
        select: u16,
    ) -> Option<Prepared> {
        let frame = self;
        let list = &mut *bank.descriptor_ptr();
        let n = list.count;
        let entries = bank.freeze().prefix(n)?;
        list.rows = entries.pointer();
        let host = NativeHost { app };
        // The band host maps hints in place, so restore logical order every time.
        if kind == xp_ui::settings::protocol::SYNC {
            list.footer = [
                host.translate(STR_BACK).as_ptr(),
                c"".as_ptr(),
                c"".as_ptr(),
                c"".as_ptr(),
            ];
        } else if list.remap_captions.is_null() {
            list.footer =
                [STR_BACK, select, STR_DIR_UP, STR_DIR_DOWN].map(|id| host.translate(id).as_ptr());
        }
        host.layout(&mut frame.layout);
        frame.layout.kind = kind;
        frame.layout.flags |= list.remap_error;
        let scene = frame.layout_rows(&mut Rows::borrow(app, entries), n, arena)?;
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        let bands = {
            list.commands = arena.pointer();
            list.capacity = arena.capacity();
            recorded::prepare(app, list, &scene)
        };
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        let shown = bands.is_some();
        #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
        let shown = false;
        if !shown {
            #[cfg(feature = "band-only")]
            return None;
            #[cfg(not(feature = "band-only"))]
            {
                let mut loan = Buffered {
                    host,
                    bank: &bank,
                    layout: &frame.layout,
                };
                // SAFETY: The table, this exact loan and all scene commands
                // stay live together until paint returns. No callback escapes.
                if scene::paint(
                    app.resources,
                    &scene,
                    &xp_ui::ffi::Paint {
                        context: core::ptr::from_mut(&mut loan).cast(),
                        resource_valid: Some(valid),
                        resource: Some(draw),
                        clear: None,
                        text: None,
                    },
                ) == 0
                {
                    return None;
                }
            }
        }
        Some(Prepared {
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            bands,
            refresh: scene.refresh,
        })
    }
}

#[cfg(not(feature = "band-only"))]

struct Buffered<'a, 'b> {
    host: NativeHost,
    bank: &'a Sealed<'b, &'b mut PaintedList>,
    layout: &'a view::Layout,
}

#[cfg(not(feature = "band-only"))]
type Io = *mut c_void;
#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn valid(_: Io, id: u32, generation: u32) -> u8 {
    u8::from(id != 0 && generation == 1)
}
#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn draw(
    raw: Io,
    _: *const xp_core::glyph::GlyphTarget,
    command: *const xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
) {
    // SAFETY: Frame::prepare submits this callback with a matching Buffered
    // and calls it synchronously on a command in the initialized prefix.
    let c = &*command;
    let loan = &*raw.cast::<Buffered>();
    let list = loan.bank.descriptor();
    let host = &loan.host;
    // SAFETY: Seal covers the terminated title, remap captions and four
    // translated hints. RenderLock covers the target through submission.
    match c.resource {
        view::HEADER => crate::app::header::reader(
            c.rect,
            abi::Text::from_terminated(CStr::from_ptr(list.title).to_bytes_with_nul()),
            false,
        ),
        0x8000_0004..=0x8000_0007 if !list.remap_captions.is_null() => {
            caption(host, &*list.remap_captions, c, clip);
        }
        view::PREVIEW => preview(host.app, loan.layout, clip),
        view::FOOTER if !list.remap_captions.is_null() => {
            let labels = list
                .footer
                .map(|p| abi::Text::from_terminated(CStr::from_ptr(p).to_bytes_with_nul()));
            crate::app::hints::paint_ordered(host.app.resources, &labels, None, true);
        }
        view::FOOTER => {
            let labels = list
                .footer
                .map(|p| abi::TerminatedText::from_cstr(CStr::from_ptr(p)));
            host.app.resources.draw_footer(&labels);
        }

        handle => {
            if let Some(rows) = loan.bank.freeze().prefix(list.count) {
                if let Ok(text) = rows.text(handle) {
                    host.text(c, clip, text);
                }
            }
        }
    }
}

#[cfg(not(feature = "band-only"))]
#[inline(never)]
unsafe fn caption(
    host: &NativeHost,
    captions: &super::RemapCaptions,
    c: &xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
) {
    use crate::app::text_fit::{fit_label, Fit, Measure};
    use xp_ui::scene::{Command, Kind, Rect};
    let services = host.app.resources;
    let i = (c.resource - 0x8000_0004) as usize;
    let source = CStr::from_ptr(captions.labels[i]).to_bytes();
    let prompt = i == 0;
    let lyra = prompt && matches!(captions.theme, 1 | 2);
    let [small, ui10, ui12] = captions.fonts;
    let font = if lyra {
        ui10
    } else if prompt {
        ui12
    } else {
        small
    };
    let r = c.rect;
    let pad = captions.padding;
    let width = i32::from(r.w - 2 * pad);
    let fit = Fit {
        services: Measure::Resources(services),
        font,
        bold: false,
        width,
    };
    let mut line = [0; crust_app::settings_widgets::buttons::CAPTION_BYTES];
    if source.len() + 4 > line.len() {
        return;
    }
    let len = fit_label(source, &mut line, width, |bytes| fit.measure(bytes));
    let text = abi::Text::from_terminated(&line[..=len]);
    let x = if prompt {
        r.x + pad
    } else {
        ((i32::from(r.w) - services.text_width(text, font, 0)) / 2) as i16
    };
    let cmd = Command {
        font,
        rect: Rect {
            x,
            y: r.y + if lyra { 6 } else { 0 },
            ..Default::default()
        },
        ..Default::default()
    };
    services.draw_text(&cmd, clip, text);
    if lyra {
        scene::shape(&Command {
            kind: Kind::Line as u8,
            rect: Rect {
                x: r.x,
                y: r.y + r.h - 1,
                w: r.w - 1,
                h: 0,
            },
            width: 1,
            corners: 15,
            ..Default::default()
        });
    }
}

#[cfg(not(feature = "band-only"))]
#[inline(never)]
unsafe fn preview(app: &App, l: &view::Layout, clip: xp_ui::scene::Rect) {
    use crate::app::epub::{abi::StatusPhase, status_paint};
    let mut facts = xp_ui::reader::status::Facts::default();
    app.epub.sample_status_facts(&mut facts, StatusPhase::Live);
    facts.screen_height -= i32::from(l.hints_height);
    let r = app.resources;
    let title = match facts.title_mode {
        0 => r.translate(STR_EXAMPLE_BOOK),
        1 => r.translate(STR_EXAMPLE_CHAPTER),
        _ => abi::Text::from_bytes(b""),
    };
    status_paint::preview(facts, title);
    let caption = r.translate(STR_PREVIEW);
    let mut cmd = xp_ui::scene::Command {
        font: l.help_font,
        ..Default::default()
    };
    cmd.rect.x = ((i32::from(l.list.screen.w) - r.text_width(caption, l.help_font, 0)) / 2) as i16;
    cmd.rect.y = l.list.screen.h - l.preview_height - l.hints_height - 40;
    r.draw_text(&cmd, clip, caption);
}
