//! The Settings list owners share the same synchronous view builder.
//! Only the stable PaintedList and command tail survive a prepare. The layout
//! callbacks borrow the frame for this call and are never used for replay.
#[cfg(not(feature = "band-only"))]
use super::abi;
use super::{App, NativeHost, NativeMemory, PaintedList};
use crate::app::scene;
use core::{
    ffi::{c_char, c_void, CStr},
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::{Buffer, SceneView},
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

struct Loan {
    app: &'static App,
    list: *const PaintedList,
    #[cfg(not(feature = "band-only"))]
    layout: *const view::Layout,
}
type Io = *mut c_void;
unsafe fn host(raw: Io) -> NativeHost {
    NativeHost {
        app: (*raw.cast::<Loan>()).app,
    }
}
unsafe extern "C" fn width(raw: Io, s: *const c_char, font: i32, style: u8) -> i32 {
    host(raw).width(CStr::from_ptr(s), font, style)
}
unsafe extern "C" fn height(raw: Io, s: *const c_char, font: i32, style: u8, n: u8, w: i16) -> i32 {
    host(raw).height(CStr::from_ptr(s), font, style, n, w)
}
unsafe extern "C" fn line(raw: Io, font: i32) -> i32 {
    host(raw).line(font)
}
unsafe extern "C" fn row(raw: Io, i: u16, out: *mut list::DataRow) -> u8 {
    let list = &*(*raw.cast::<Loan>()).list;
    if i >= list.count {
        return 0;
    };
    out.write(*list.rows.add(i.into()));
    1
}

pub(in crate::app) struct Prepared {
    native: *mut c_void,
    refresh: u8,
}

impl Prepared {
    pub unsafe fn finish(self, app: &App, refresh: bool) {
        if refresh && self.refresh != 0 {
            (app.resources.refresh)(self.refresh)
        }
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if !self.native.is_null() {
            scene::xp_native_simple_band_release(self.native)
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
    // The transient service table and buffer are used only during layout.
    #[inline(never)]
    unsafe fn layout_rows(
        &mut self,
        raw: Io,
        n: u16,
        arena: &mut Commands<NativeMemory>,
        scene: &mut SceneView,
    ) -> bool {
        let frame = self;
        let services = list::Services {
            context: raw,
            row: Some(row),
            width: Some(width),
            height: Some(height),
            line: Some(line),
            count: n,
            reserved: 0,
        };

        loop {
            let capacity = arena.capacity();
            if !arena.reserve(capacity) {
                return false;
            }
            let buf = Buffer {
                commands: arena.pointer(),
                hits: ptr::null_mut(),
                command_capacity: capacity - receipt_slots(frame.layout.kind),
                hit_capacity: 0,
            };
            match list::view(
                &frame.snapshot,
                &frame.layout,
                &services,
                &buf,
                &mut frame.next,
                scene,
                &mut frame.hits,
            ) {
                1 => return true,
                2 if arena.reserve(capacity + 16) => {}
                _ => return false,
            }
        }
    }

    #[inline(never)]
    pub unsafe fn prepare(
        &mut self,
        app: &'static App,
        list: &mut PaintedList,
        arena: &mut Commands<NativeMemory>,
        kind: u8,
        select: u16,
    ) -> Option<Prepared> {
        let frame = self;
        let n = list.count;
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
        let loan = Loan {
            app,
            list,
            #[cfg(not(feature = "band-only"))]
            layout: &frame.layout,
        };
        let raw = ptr::from_ref(&loan).cast_mut().cast();
        let mut scene: SceneView = core::mem::zeroed();
        if !frame.layout_rows(raw, n, arena, &mut scene) {
            return None;
        }
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let native = {
            list.commands = arena.pointer();
            list.capacity = arena.capacity();

            scene::xp_native_simple_band_prepare(
                scene::SimpleScreen::PaintedList,
                ptr::null(),
                size_of::<PaintedList>(),
                &scene,
                &core::mem::zeroed(),
                ptr::from_mut(list).cast(),
            )
        };
        #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
        let native = ptr::null_mut::<c_void>();
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        // A truncated list or a second font pass may have discarded the
        // original plan. Only bind the sample from an installed preview.
        if !native.is_null() && list.preview_installed != 0 {
            if let Some(preview) = list.preview.as_mut() {
                preview.commit();
            }
        }
        if native.is_null() {
            #[cfg(feature = "band-only")]
            return None;
            #[cfg(not(feature = "band-only"))]
            if scene::paint(
                app.resources,
                &scene,
                &xp_ui::ffi::Paint {
                    context: raw,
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
        Some(Prepared {
            native,
            refresh: scene.refresh,
        })
    }
}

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
    let c = &*command;
    let list = &*(*raw.cast::<Loan>()).list;
    let host = host(raw);
    match c.resource {
        view::HEADER => crate::app::header::reader(
            c.rect,
            abi::Text::from_terminated(CStr::from_ptr(list.title).to_bytes_with_nul()),
            false,
        ),
        0x8000_0004..=0x8000_0007 if !list.remap_captions.is_null() => {
            caption(host, &*list.remap_captions, c, clip);
        }
        view::PREVIEW => preview(host.app, &*(*raw.cast::<Loan>()).layout, clip),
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
            let h = handle.wrapping_sub(1);
            if h / 4 >= list.count.into() {
                return;
            };
            let row = &*list.rows.add((h / 4) as usize);
            let text = match h % 4 {
                0 => row.label,
                1 => row.subtitle,
                2 => row.value,
                _ => return,
            };
            if !text.is_null() {
                host.text(c, clip, CStr::from_ptr(text))
            }
        }
    }
}

#[cfg(not(feature = "band-only"))]
#[inline(never)]
unsafe fn caption(
    host: NativeHost,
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
    let mut line = [0; xp_ui::settings::buttons::CAPTION_BYTES];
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
    (app.epub.status_facts)(&mut facts, StatusPhase::Live);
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
