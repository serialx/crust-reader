//! Button guides share the App text pass and borrow its pixel target or recording plan.
use super::{abi, text_paint};
use crate::page_render::direct::Target;
use core::{ffi::c_void, ptr, slice};
use xp_core::{glyph::Clip, strip::Strip};
use xp_ui::scene::{Command, Kind, Rect};

#[repr(C)]
struct Facts {
    regular: i32,
    small: i32,
    buttons: [u8; 4],
    roles: [u8; 4],
    theme: u8,
    height: u8,
    follow: u8,
    prepared: u8,
    replaying: u8,
}
#[cfg(not(feature = "app-test"))]
#[repr(C)]
struct Hints {
    sample: unsafe extern "C" fn(*mut c_void, *mut Facts),
}
#[cfg(not(feature = "app-test"))]
extern "C" {
    static XP_BUTTON_HINTS: Hints;
}

#[cfg(not(feature = "app-test"))]
#[inline(never)]
pub(super) unsafe fn paint(services: &abi::Resources, labels: &[abi::Text], clip: Option<Rect>) {
    paint_ordered(services, labels, clip, false)
}

#[cfg(not(feature = "app-test"))]
#[inline(never)]
pub(super) unsafe fn paint_ordered(
    services: &abi::Resources,
    labels: &[abi::Text],
    clip: Option<Rect>,
    physical: bool,
) {
    let mut target = core::mem::MaybeUninit::uninit();
    let cache = crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0;
    let target = target.assume_init_mut();
    let mut facts = core::mem::MaybeUninit::uninit();
    (XP_BUTTON_HINTS.sample)(target.native, facts.as_mut_ptr());
    if physical {
        let f = facts.assume_init_mut();
        f.roles = f.buttons;
        f.follow = 0;
    }
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    let plan = (super::text_paint::XP_APP_TEXT_FACTS.plan)(target.native);
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    let plan = ptr::null_mut();
    if cache {
        target.glyphs.scanning = crate::font_runtime::scanning(target.fonts);
    }
    compose(
        &mut Canvas {
            services,
            target,
            cache,
            plan,
            facts: facts.assume_init_ref(),
        },
        labels,
        clip,
    );
}

struct Canvas<'a> {
    services: &'a abi::Resources,
    target: &'a mut Target,
    cache: bool,
    plan: *mut c_void,
    facts: &'a Facts,
}

// The panel dimensions are in native order. Only QR replaces the caller's logical clip.
fn portrait_clip(r: Rect, orientation: u8, width: i32, height: i32) -> Clip {
    let (x, y, w, h) = (
        i32::from(r.x),
        i32::from(r.y),
        i32::from(r.w),
        i32::from(r.h),
    );
    let (left, top, w, h) = match orientation {
        1 => (y, height - x - w, h, w),
        2 => (width - x - w, height - y - h, w, h),
        3 => (width - y - h, x, h, w),
        _ => (x, y, w, h),
    };
    Clip {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

#[inline(never)]
unsafe fn compose(canvas: &mut Canvas<'_>, labels: &[abi::Text], clip: Option<Rect>) {
    let f = canvas.facts;
    if f.height == 0 {
        return;
    }
    let g = &mut canvas.target.glyphs;
    let orientation = g.orientation;
    if let Some(r) = clip {
        g.clip = portrait_clip(r, orientation, g.height, g.width);
    }
    g.orientation = 0;
    let gray = g.plane != 0 && g.absolute == 0;
    let wide = g.height >= 528;
    let bottom = g.width as i16;
    let width = g.height as i16;
    // Six-label keypads follow screen axes. Ordinary navigation only reverses page direction.
    let mut mapped = [abi::Text::from_bytes(&[]); 4];
    let rotation = if f.follow == 0 { 0 } else { orientation };
    let pair = if labels.len() == 6 && rotation & 1 != 0 {
        4
    } else {
        2
    };
    for (label, &button) in mapped.iter_mut().zip(&f.buttons) {
        if let Some(role) = f.roles.iter().position(|&id| id == button) {
            let i = if role < 2 {
                role
            } else {
                pair + ((role - 2) ^ usize::from(rotation >= 2))
            };
            // A one-label diagnostic shows Back only when it maps to button one.
            if labels.len() == 1 {
                if role == 0 {
                    *label = labels[0];
                }
                break;
            }
            *label = labels[i];
        }
    }
    let top = bottom - i16::from(f.height);
    let (xs, w, radius, font): (&[i16; 4], _, _, _) = match f.theme {
        0 => (
            if wide {
                &[38, 154, 268, 384]
            } else {
                &[25, 130, 245, 350]
            },
            106,
            0,
            f.regular,
        ),
        1 | 2 => (
            if wide {
                &[65, 157, 291, 383]
            } else {
                &[58, 146, 254, 342]
            },
            80,
            6,
            f.small,
        ),
        3 => return canvas.groups(&mapped, top, (width - 50) / 2, gray),
        _ => return,
    };
    for (&x, &label) in xs.iter().zip(&mapped) {
        if label.len == 0 && radius == 0 {
            continue;
        }
        let h = if label.len == 0 {
            15
        } else {
            i16::from(f.height)
        };
        let r = Rect {
            x,
            y: bottom - h,
            w,
            h,
        };
        if !gray && radius == 0 && f.replaying != 0 {
            canvas.shape(r, 0, 0, 0, 0);
            canvas.shape(
                Rect {
                    x: x + 1,
                    y: r.y + 1,
                    w: w - 2,
                    h: h - 2,
                },
                1,
                0,
                0,
                0,
            );
        } else {
            canvas.shape(r, (!gray) as u8, 0, radius, 15);
            if gray {
                continue;
            }
            canvas.shape(r, 0, 1, radius, if radius == 0 { 15 } else { 3 });
        }
        if label.len != 0 {
            canvas.label(font, label, r);
        }
    }
}
impl Canvas<'_> {
    // End the exclusive pixel loan before any glyph or plan operation.
    #[inline(never)]
    unsafe fn shape(&self, rect: Rect, paint: u8, width: u8, radius: u8, corners: u8) {
        let cmd = Command {
            rect,
            paint,
            width,
            radius,
            corners,
            kind: if width == 0 { Kind::Fill } else { Kind::Stroke } as u8,
            ..Default::default()
        };
        let g = &self.target.glyphs;
        #[cfg(feature = "display-uc8253")]
        if !self.plan.is_null() {
            crate::ui_plan::xp_ui_plan_shape(&mut *self.plan.cast(), &cmd, g.clip, 0);
            return;
        }
        if g.scanning != 0 || g.buffer.is_null() || (cfg!(feature = "band-only") && g.strip == 0) {
            return;
        }
        let mut pixels = ptr::read(g);
        pixels.plane = 0;
        if let Some(mut strip) = Strip::new(
            pixels,
            slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize),
        ) {
            xp_ui::draw::geometry(&mut strip, &cmd);
        }
    }
    #[inline(never)]
    unsafe fn groups(&self, labels: &[abi::Text; 4], y: i16, w: i16, gray: bool) {
        let font = self.facts.small;
        let h = i16::from(self.facts.height) - 10;
        let left = Rect { x: 20, y, w, h };
        let right = Rect { x: 30 + w, ..left };
        let measure = !gray && self.facts.replaying == 0;
        let top = if measure {
            y + (h - self.services.line_height(font) as i16) / 2
        } else {
            0
        };
        self.shape(left, (!gray) as u8, 0, 0, 15);
        self.shape(right, (!gray) as u8, 0, 0, 15);
        if gray {
            return;
        }
        self.shape(left, 0, 2, 15, 15);
        let widths = [1, 3].map(|i| {
            if measure {
                self.services.text_width(labels[i], font, 0) as i16
            } else {
                0
            }
        });
        // The left group's text may overlap the right border. Keep paint order.
        for (i, group) in [left, right].iter().enumerate() {
            if i == 1 {
                self.shape(*group, 0, 2, 15, 15);
            }
            let end = group.x + w - 16 - widths[i];
            let start = Rect {
                x: group.x + 16,
                y: top,
                w: 0,
                h: 0,
            };
            if i == 1 || labels[i * 2].len != 0 {
                self.label(font, labels[i * 2], start);
            }
            self.label(font, labels[i * 2 + 1], Rect { x: end, ..start });
        }
    }

    #[inline(never)]
    unsafe fn label(&self, font: i32, label: abi::Text, rect: Rect) {
        let c = Command {
            font,
            rect,
            kind: Kind::HintText as u8,
            max_lines: if rect.w == 0 { 0 } else { 2 },
            ..Default::default()
        };
        let bytes = label.bytes().unwrap_or_default();
        #[cfg(any(
            feature = "simple-band-compare",
            all(feature = "display-uc8253", target_os = "none")
        ))]
        if self.facts.prepared != 0 {
            // compose already set the portrait orientation and clip on this local loan.
            text_paint::prepared::paint(&c, bytes, self.target, self.cache);
            return;
        }
        text_paint::draw(&c, bytes, self.target, self.cache, self.plan);
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_app_test_hints(
    services: &abi::Resources,
    target: &mut Target,
    facts: &Facts,
    labels: *const abi::Text,
    count: usize,
    clip: *const Rect,
    plan: *mut c_void,
) {
    compose(
        &mut Canvas {
            services,
            target,
            cache: true,
            plan,
            facts,
        },
        slice::from_raw_parts(labels, count),
        clip.as_ref().copied(),
    );
}
