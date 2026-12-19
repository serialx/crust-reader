//! The two Settings list owners share the same synchronous view builder.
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

impl Frame {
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
        list.footer =
            [STR_BACK, select, STR_DIR_UP, STR_DIR_DOWN].map(|id| host.translate(id).as_ptr());
        host.layout(&mut frame.layout);
        frame.layout.kind = kind;
        let loan = Loan { app, list };
        let raw = ptr::from_ref(&loan).cast_mut().cast();
        let services = list::Services {
            context: raw,
            row: Some(row),
            width: Some(width),
            height: Some(height),
            line: Some(line),
            count: n,
            reserved: 0,
        };

        let mut scene: SceneView = core::mem::zeroed();
        loop {
            let capacity = arena.capacity();
            if !arena.reserve(capacity) {
                return None;
            }
            let buf = Buffer {
                commands: arena.pointer(),
                hits: ptr::null_mut(),
                command_capacity: capacity,
                hit_capacity: 0,
            };
            match list::view(
                &frame.snapshot,
                &frame.layout,
                &services,
                &buf,
                &mut frame.next,
                &mut scene,
                &mut frame.hits,
            ) {
                1 => break,
                2 if arena.reserve(capacity + 16) => {}
                _ => return None,
            }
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
        view::FOOTER => {
            let labels = bank
                .list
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
