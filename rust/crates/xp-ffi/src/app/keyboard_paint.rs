//! One already placed key. The row walker owns selection and the current layer.
use super::{abi, Command, PaintKey, Rect};
use core::{ffi::CStr, mem::MaybeUninit, ptr};
use xp_core::{
    i18n::ids::{STR_KEY_MODE_ABC, STR_KEY_MODE_SYMBOLS, STR_OK_BUTTON},
    strip::Strip,
};
use xp_ui::scene::Kind;

#[repr(C)]
struct Assets {
    body: i32,
    small: i32,
    shift24: unsafe extern "C" fn() -> *const u8,
    delete28: unsafe extern "C" fn() -> *const u8,
    globe24: unsafe extern "C" fn() -> *const u8,
}
extern "C" {
    static XP_KEYBOARD_ASSETS: Assets;
    #[cfg(all(feature = "app-test", feature = "display-uc8253"))]
    fn xp_test_keyboard_plan() -> *mut core::ffi::c_void;
}

/// The font of the tips and of the alternate characters.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
pub(super) fn small_font() -> i32 {
    unsafe { XP_KEYBOARD_ASSETS.small }
}

// Persisted layout bit position in KeyboardLayoutSet.h, independent of SDK enum values.
fn small_label(layout: u8, symbols: bool) -> bool {
    const ARABIC: u8 = 9;
    layout == ARABIC && !symbols
}

#[cfg(feature = "app-test")]
#[no_mangle]
extern "C" fn xp_test_keyboard_small_label(layout: u8, symbols: bool) -> bool {
    small_label(layout, symbols)
}

enum Face {
    Icon(Icon),
    Label(abi::Text),
    Alternate(abi::Text, abi::Text),
}

// The caller holds the render lock. Key strings are copied into zero-filled
// arrays by keyboard_view::paint_key and translations are terminated loans.
#[inline(never)]
pub(super) unsafe fn key(
    services: &abi::Resources,
    command: &Command,
    key: &PaintKey,
    layout: u8,
    symbols: bool,
    abc: bool,
) {
    let r = command.rect;
    let assets = &XP_KEYBOARD_ASSETS;
    #[cfg(feature = "app-test")]
    if assets.body == 0 && assets.small == 0 {
        return;
    }
    if r.w < 10 || r.h < 10 {
        return;
    }
    // KeyKind values in the pinned SDK. Symbol Shift carries its own label.
    const NORMAL: u8 = 0;
    const SHIFT: u8 = 1;
    const MODE: u8 = 2;
    const SPACE: u8 = 3;
    const DELETE: u8 = 4;
    const OK: u8 = 5;
    const LANG: u8 = 7;
    let face = match key.kind {
        SHIFT if key.label_present == 0 => Face::Icon((assets.shift24, 24)),
        DELETE => Face::Icon((assets.delete28, 28)),
        LANG => Face::Icon((assets.globe24, 24)),
        MODE => Face::Label(services.translate(if abc {
            STR_KEY_MODE_ABC
        } else {
            STR_KEY_MODE_SYMBOLS
        })),
        OK => Face::Label(services.translate(STR_OK_BUTTON)),
        SPACE => Face::Label(abi::Text::from_terminated(b"\0")),
        NORMAL if key.alternate_present != 0 => {
            Face::Alternate(terminated(&key.label), terminated(&key.alternate))
        }
        _ => Face::Label(terminated(&key.label)),
    };
    let selected = u8::from(command.paint != 0);
    let font = if small_label(layout, symbols) {
        assets.small
    } else {
        assets.body
    };
    let mut c = Command {
        rect: Rect {
            x: r.x + 4,
            y: r.y + 2,
            w: r.w - 8,
            h: r.h - 4,
        },
        paint: selected,
        font,
        align: 1,
        max_lines: 1,
        ..Command::default()
    };
    let (label, alternate) = match face {
        Face::Icon(icon) => return frame(r, selected, Some(icon)),
        Face::Label(label) => {
            frame(r, selected, None);
            return services.draw_text(&c, canvas(), label);
        }
        Face::Alternate(label, alternate) => (label, alternate),
    };
    frame(r, selected, None);
    // Preserve the SDK's alternate-hint inset, then keep the primary line
    // inside the tile even when there is no room for the four-pixel gap.
    let height = services.line_height(font) as i16;
    let alt = services.line_height(assets.small) as i16;
    let trim = ((r.h / 5).min(r.h - height - 8) - 8).max(0);
    let hint = r.y + 2 + trim / 2;
    let top = (hint + alt + 4)
        .max(r.y + (r.h - height) / 2)
        .min(r.y + r.h - 2 - height)
        .max(r.y + 2);
    let offset = if key.label[0].is_ascii_digit() && key.label[1] == 0 {
        6.min((r.w - 5) / 2)
    } else {
        0
    };
    if height > 0 {
        c.rect = Rect {
            x: r.x + 2,
            y: top,
            w: r.w - 4 - 2 * offset,
            h: height,
        };
        services.draw_text(&c, canvas(), label);
    }
    c.rect = Rect {
        x: r.x + 2,
        y: hint,
        w: (r.w - 12).max(1),
        h: alt,
    };
    c.font = assets.small;
    c.align = 2;
    services.draw_text(&c, canvas(), alternate);
}

fn terminated(buffer: &[u8]) -> abi::Text {
    abi::Text::from_terminated(
        CStr::from_bytes_until_nul(buffer)
            .unwrap_or_default()
            .to_bytes_with_nul(),
    )
}

// SDK labels inherit the renderer clip, including ink beyond the line box.
fn canvas() -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: i16::MAX,
        h: i16::MAX,
    }
}

type Icon = (unsafe extern "C" fn() -> *const u8, u16);

// Loan the current band or plan only through geometry and mask composition.
// No buffer reference survives the next call into the text renderer.
#[inline(never)]
unsafe fn frame(r: Rect, selected: u8, icon: Option<Icon>) {
    let mut target = MaybeUninit::uninit();
    let cached = crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0;
    let target = target.assume_init_mut();
    let g = &mut target.glyphs;
    let mut shape = Command {
        rect: r,
        kind: Kind::Fill as u8,
        paint: 1 - selected,
        radius: 3,
        corners: 15,
        ..Command::default()
    };
    let icon = icon.map(|(source, size)| {
        let side = r.w.min(r.h).min(size as i16);
        (
            source(),
            size,
            Rect {
                x: r.x + (r.w - side) / 2,
                y: r.y + (r.h - side) / 2,
                w: side,
                h: side,
            },
        )
    });
    #[cfg(feature = "display-uc8253")]
    {
        use crate::ui_plan::{xp_ui_plan_image, xp_ui_plan_shape, Image};
        #[cfg(all(target_os = "none", not(feature = "app-test")))]
        let plan = (super::super::text_paint::XP_APP_TEXT_FACTS.plan)(target.native)
            .cast::<crate::ui_plan::Plan>();
        #[cfg(feature = "app-test")]
        let plan = xp_test_keyboard_plan().cast::<crate::ui_plan::Plan>();
        #[cfg(not(any(target_os = "none", feature = "app-test")))]
        let plan = ptr::null_mut::<crate::ui_plan::Plan>();
        if let Some(plan) = plan.as_mut() {
            xp_ui_plan_shape(plan, &shape, g.clip, g.orientation);
            outline(&mut shape);
            xp_ui_plan_shape(plan, &shape, g.clip, g.orientation);
            if let Some((bits, size, rect)) = icon {
                let image = Image {
                    bits,
                    width: size,
                    height: size,
                    rect,
                    mode: 2,
                    rotation: 0,
                    flags: 1 | (selected << 1),
                };
                xp_ui_plan_image(plan, &image, g.clip, g.orientation, true);
            }
            return;
        }
    }
    if g.buffer.is_null()
        || !g.valid()
        || (cfg!(feature = "band-only") && g.strip == 0)
        || (cached && crate::font_runtime::scanning(target.fonts) != 0)
    {
        return;
    }
    let bytes = core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
    if let Some(mut strip) = Strip::new(ptr::read(g), bytes) {
        xp_ui::draw::replay_geometry(&mut strip, &shape);
        outline(&mut shape);
        xp_ui::draw::replay_geometry(&mut strip, &shape);
    }
    if let Some((bits, size, rect)) = icon {
        super::super::icons::key(g, bits, size, rect, selected == 0);
    }
}
fn outline(c: &mut Command) {
    c.kind = Kind::Stroke as u8;
    c.paint = 0;
    c.width = 1;
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_keyboard_key(
    services: &abi::Resources,
    command: &Command,
    value: &PaintKey,
    layout: u8,
    symbols: bool,
    abc: bool,
) {
    key(services, command, value, layout, symbols, abc);
}
