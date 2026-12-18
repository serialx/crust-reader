//! RenderLock is held through preparation, hit publication and display transfer.
//! The command tail remains available for sleep until the next draw or exit.
use super::*;
use crate::app::{epub::manual_sync::paint::metrics, scene};
use core::ffi::{c_char, c_void, CStr};
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::{Buffer, SceneView},
    runtime::Publication,
    settings::view,
};

pub(super) struct Frame {
    snapshot: ListState,
    next: ListState,
    hits: hits::Layout,
    layout: view::Layout,
}

type Io = *mut c_void;
unsafe fn host(raw: Io) -> NativeHost {
    NativeHost {
        app: (*raw.cast::<Editor>()).app,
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
    let bank = &*(*raw.cast::<Editor>()).bank.get();
    let Some(data) = bank.rows.get(usize::from(i)) else {
        return 0;
    };
    out.write(*data);
    1
}

impl Editor {
    pub(super) fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        unsafe {
            let arena = &*self.commands.get();
            scene::forget_command_source((arena.pointer(), arena.capacity().into()));
        }
    }
    #[inline(never)]
    pub(in crate::app) fn render(&self) {
        self.forget();
        if !unsafe { metrics(self.app, true, || self.build()) } {
            self.model.with(|m| {
                if cfg!(feature = "band-only") {
                    m.gate.reject_until_input()
                } else {
                    m.gate.reject()
                }
                m.ready = false;
                m.state.active = -1;
                m.state.pending_scroll = 0;
                m.state.last_repeat = 0;
                m.state.navigation_revision = m.state.navigation_revision.wrapping_add(1);
            });
        }
    }
    #[inline(never)]
    unsafe fn build(&self) -> bool {
        let n = (*self.bank.get()).list.count;
        if n == 0 {
            return false;
        }
        let frame = &mut *self.frame.get();
        frame.snapshot = self.model.with(|m| m.state);
        let host = NativeHost { app: self.app };
        host.layout(&mut frame.layout);
        frame.layout.kind = BLE;
        let raw = ptr::from_ref(self).cast_mut().cast();
        let services = list::Services {
            context: raw,
            row: Some(row),
            width: Some(width),
            height: Some(height),
            line: Some(line),
            count: n,
            reserved: 0,
        };
        let arena = &mut *self.commands.get();
        let mut scene: SceneView = core::mem::zeroed();
        loop {
            let capacity = arena.capacity();
            if !arena.reserve(capacity) {
                return false;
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
                _ => return false,
            }
        }
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let native = {
            let list = ptr::addr_of_mut!((*self.bank.get()).list);
            (*list).commands = arena.pointer();
            (*list).capacity = arena.capacity();
            (*list).footer = [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN]
                .map(|id| host.translate(id).as_ptr());
            scene::xp_native_simple_band_prepare(
                scene::SimpleScreen::PaintedList,
                ptr::null(),
                size_of::<rows::PaintedList>(),
                &scene,
                &core::mem::zeroed(),
                list.cast(),
            )
        };
        #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
        let native = ptr::null_mut::<c_void>();
        if native.is_null() {
            #[cfg(feature = "band-only")]
            return false;
            #[cfg(not(feature = "band-only"))]
            if scene::paint(
                self.app.resources,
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
                return false;
            }
        }
        let current = self.model.with(|m| {
            m.ready = m
                .gate
                .publish(m.state.navigation_revision == frame.next.navigation_revision)
                == Publication::Current;
            if m.ready {
                m.state.publish(&frame.next, frame.snapshot.pending_scroll);
                m.hits = frame.hits;
            }
            m.ready
        });
        if !current {
            self.app.request(false)
        }
        if scene.refresh != 0 {
            (self.app.resources.refresh)(scene.refresh)
        }
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if !native.is_null() {
            scene::xp_native_simple_band_release(native)
        }
        true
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
    let bank = &*(*raw.cast::<Editor>()).bank.get();
    let host = host(raw);
    match c.resource {
        view::HEADER => crate::app::header::reader(
            c.rect,
            abi::Text::from_terminated(CStr::from_ptr(bank.list.title).to_bytes_with_nul()),
            false,
        ),
        view::FOOTER => host.footer(),
        handle => {
            let h = handle.wrapping_sub(1);
            let Some(row) = bank.rows.get((h / 4) as usize) else {
                return;
            };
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
