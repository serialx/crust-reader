//! Static masks borrowed for a single paint or retained by the active plan.
use core::ffi::c_void;
use xp_core::glyph::{Clip, GlyphTarget, Surface};
use xp_ui::{reader_chrome::toolbar, scene::Rect};

mod placeholder;
pub(super) use placeholder::*;

#[repr(C)]
struct Icons {
    bookmark32: *const u8,
    trash24: *const u8,
    toolbar24: [*const u8; 5],
    settings32: [*const u8; 6],
    key_delete28: unsafe extern "C" fn() -> *const u8,
    current_plan: unsafe extern "C" fn() -> *mut c_void,
    cover32: *const u8,
}
#[derive(Clone, Copy)]
enum Icon {
    Reader(u32),
    Settings(u32),
    Network(*const u8),
    #[cfg(not(any(feature = "band-only", feature = "app-test")))]
    File(*const u8),
}

extern "C" {
    static XP_READER_ICONS: Icons;
}

pub(super) unsafe fn current_plan() -> *mut c_void {
    (XP_READER_ICONS.current_plan)()
}

/// The 28x28 Mask1 image of the delete key.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
pub(super) unsafe fn key_delete() -> *const u8 {
    (XP_READER_ICONS.key_delete28)()
}

#[cfg(not(feature = "app-test"))]
#[inline(always)]
pub(super) unsafe fn draw(id: u32, rect: Rect, clip: Rect, paint: u8) {
    current(Icon::Reader(id), rect, clip, paint);
}

/// The 32x32 mask of a row in the Settings root.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(super) unsafe fn settings_bits(row: usize) -> *const u8 {
    let icons = &XP_READER_ICONS.settings32;
    icons.get(row).copied().unwrap_or(core::ptr::null())
}

pub(super) unsafe fn settings(id: u8, rect: Rect, clip: Rect, paint: u8) {
    current(Icon::Settings(u32::from(id)), rect, clip, paint);
}

/// The mode row lends a static 32x32 Mask1 image under the render lock.
pub(super) unsafe fn network(bits: *const u8, rect: Rect, clip: Rect, paint: u8) {
    current(Icon::Network(bits), rect, clip, paint);
}

#[inline(never)]
unsafe fn current(icon: Icon, rect: Rect, clip: Rect, paint: u8) {
    let mut target = core::mem::MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(target.as_mut_ptr());
    compose(
        &XP_READER_ICONS,
        &mut target.assume_init_mut().glyphs,
        icon,
        rect,
        clip,
        paint,
        (XP_READER_ICONS.current_plan)(),
    );
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_icon(
    icons: &Icons,
    g: &GlyphTarget,
    plan: *mut c_void,
    network: *const u8,
    settings: bool,
    id: u32,
    rect: Rect,
    clip: Rect,
    paint: u8,
) {
    let icon = if !network.is_null() {
        Icon::Network(network)
    } else if settings {
        Icon::Settings(id)
    } else {
        Icon::Reader(id)
    };
    compose(
        icons,
        &mut core::ptr::read(g),
        icon,
        rect,
        clip,
        paint,
        plan,
    );
}

// The render lock lends the active plan or the writable band/buffer for this call.
unsafe fn compose(
    icons: &Icons,
    g: &mut GlyphTarget,
    icon: Icon,
    rect: Rect,
    clip: Rect,
    paint: u8,
    plan: *mut c_void,
) {
    use Icon::{Network, Reader, Settings};
    let (bits, size, mode) = match icon {
        #[cfg(not(any(feature = "band-only", feature = "app-test")))]
        Icon::File(bits) => (bits, 24, Mode::Contain),
        Network(bits) => (bits, 32, Mode::Contain),
        Settings(id @ 1..=6) => (icons.settings32[(id - 1) as usize], 32, Mode::Contain),
        Reader(0) => (icons.bookmark32, 32u16, Mode::List),
        Reader(1) => (icons.trash24, 24, Mode::List),
        Reader(3) => ((icons.key_delete28)(), 28, Mode::List),
        Reader(id @ toolbar::CONTENTS..=toolbar::NEXT) => (
            icons.toolbar24[(id - toolbar::CONTENTS) as usize],
            24,
            Mode::Toolbar,
        ),
        Settings(_) | Reader(_) => return,
    };
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let black = mode == Mode::Toolbar || paint != 1;
    let left = i32::from(clip.x);
    let top = i32::from(clip.y);
    g.clip = Clip {
        left,
        top,
        right: left + i32::from(clip.w),
        bottom: top + i32::from(clip.h),
    };
    mask(g, bits, size, rect, black, mode, plan);
}

#[derive(PartialEq)]
pub(super) enum Mode {
    List,
    Contain,
    Toolbar,
    Cover,
    #[cfg(not(any(feature = "band-only", feature = "app-test")))]
    Panel(u8),
}

// The key lends its row-padded SDK mask and the active target under the render lock.
pub(super) unsafe fn key(g: &mut GlyphTarget, bits: *const u8, size: u16, rect: Rect, black: bool) {
    mask(
        g,
        bits,
        size,
        rect,
        black,
        Mode::List,
        core::ptr::null_mut(),
    );
}

#[cfg(not(any(feature = "band-only", feature = "app-test")))]
pub(super) unsafe fn panel(
    target: *const GlyphTarget,
    bits: *const u8,
    size: u16,
    c: &xp_ui::scene::Command,
    clip: Rect,
) {
    let mut g = core::ptr::read(target);
    g.clip = Clip {
        left: i32::from(clip.x),
        top: i32::from(clip.y),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    mask(
        &mut g,
        bits,
        size,
        c.rect,
        c.paint == 0,
        Mode::Panel(c.style),
        core::ptr::null_mut(),
    );
}

pub(super) unsafe fn mask(
    g: &mut GlyphTarget,
    bits: *const u8,
    size: u16,
    rect: Rect,
    black: bool,
    mode: Mode,
    plan: *mut c_void,
) {
    // GfxRenderer::drawPixel writes the bit directly even in a gray pass.
    g.plane = 0;
    #[cfg(feature = "display-uc8253")]
    // Reader lists record one shape per ink pixel. The other masks borrow flash images.
    if mode != Mode::List && !plan.is_null() {
        use crate::ui_plan::{xp_ui_plan_image, Image};
        let image = Image {
            bits,
            rect,
            width: size,
            height: size,
            mode: if mode == Mode::Contain { 2 } else { 0 }, // Contain or Center
            rotation: u8::from(mode == Mode::Cover),
            flags: 1 | (u8::from(!black) << 1),
        };
        xp_ui_plan_image(&mut *plan.cast(), &image, g.clip, g.orientation, true);
        return;
    }
    let mut surface = if plan.is_null() {
        if g.buffer.is_null() || !g.valid() || (cfg!(feature = "band-only") && g.strip == 0) {
            return;
        }
        Some(Surface::from_validated(
            g,
            core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize),
        ))
    } else {
        None
    };
    // Center toolbar icons at native size. Lists and keys use the SDK's 8.8 Contain scale.
    let side = i32::from(size);
    let w = i32::from(rect.w);
    let h = i32::from(rect.h);
    let rotation = match mode {
        Mode::Cover => 1,
        #[cfg(not(any(feature = "band-only", feature = "app-test")))]
        Mode::Panel(rotation) => rotation,
        _ => 0,
    };
    let dst = if !matches!(mode, Mode::List | Mode::Contain) {
        side
    } else {
        ((w.min(h) * 256 / side) * side) >> 8
    };
    let x0 = i32::from(rect.x) + (w - dst) / 2;
    let y0 = i32::from(rect.y) + (h - dst) / 2;
    let x1 = x0.max(g.clip.left).max(i32::from(rect.x));
    let x2 = (x0 + dst).min(g.clip.right).min(i32::from(rect.x) + w);
    let y1 = y0.max(g.clip.top).max(i32::from(rect.y));
    let y2 = (y0 + dst).min(g.clip.bottom).min(i32::from(rect.y) + h);
    for y in y1..y2 {
        let sy = (y - y0) * side / dst;
        for x in x1..x2 {
            let sx = (x - x0) * side / dst;
            let (sx, sy) = match rotation {
                1 => (sy, side - 1 - sx),
                2 => (side - 1 - sx, side - 1 - sy),
                3 => (side - 1 - sy, sx),
                _ => (sx, sy),
            };
            let row = bits.add((sy * ((side + 7) / 8)) as usize);
            if *row.add(sx as usize / 8) & (128 >> (sx & 7)) != 0 {
                continue;
            }
            if let Some(s) = &mut surface {
                s.pixel(x, y, black);
            } else {
                // List masks consume one shape per ink pixel in the bounded plan.
                #[cfg(feature = "display-uc8253")]
                {
                    use xp_ui::scene::{Command, Kind};
                    let cmd = Command {
                        kind: Kind::Fill as u8,
                        rect: Rect {
                            x: x as i16,
                            y: y as i16,
                            w: 1,
                            h: 1,
                        },
                        paint: u8::from(!black),
                        corners: 15,
                        ..Command::default()
                    };
                    crate::ui_plan::xp_ui_plan_shape(
                        &mut *plan.cast(),
                        &cmd,
                        g.clip,
                        g.orientation,
                    );
                }
            }
        }
    }
}

#[cfg(not(any(feature = "band-only", feature = "app-test")))]
pub(super) unsafe fn file(bits: *const u8, rect: Rect, clip: Rect, paint: u8) {
    current(Icon::File(bits), rect, clip, paint)
}

pub(super) const BOOKMARK: u32 = 0;
pub(super) const TRASH: u32 = 1;
pub(super) const KEY_DELETE: u32 = 3;
/// The mask of a list icon and its side.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(super) unsafe fn list(id: u32) -> (*const u8, u16) {
    let icons = &XP_READER_ICONS;
    match id {
        BOOKMARK => (icons.bookmark32, 32),
        TRASH => (icons.trash24, 24),
        _ => ((icons.key_delete28)(), 28),
    }
}
