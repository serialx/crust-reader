//! Button guides share the App text pass and borrow its pixel target or recording plan.
use super::{abi, text_paint};
use crate::page_render::direct::Target;
use core::{ffi::c_void, ptr, slice};
use xp_core::{
    glyph::{Clip, GlyphTarget},
    strip::Strip,
};
use xp_ui::scene::{Command, Kind, Rect};

#[repr(C)]
pub(in crate::app) struct Facts {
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
pub(in crate::app) struct Hints {
    pub(in crate::app) sample: unsafe extern "C" fn(*mut c_void, *mut Facts),
}
#[cfg(not(feature = "app-test"))]
extern "C" {
    pub(in crate::app) static XP_BUTTON_HINTS: Hints;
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
        false,
    );
}

pub(in crate::app) struct Canvas<'a> {
    services: &'a abi::Resources,
    target: &'a mut Target,
    cache: bool,
    plan: *mut c_void,
    facts: &'a Facts,
}

#[cfg(target_os = "none")]
pub(in crate::app) struct Front<'a> {
    pub(in crate::app) services: &'static abi::Resources,
    pub(in crate::app) target: &'a mut Target,
    pub(in crate::app) cache: bool,
    pub(in crate::app) facts: Facts,
    pub(in crate::app) labels: [abi::Text; 4],
}

#[cfg(target_os = "none")]
impl Front<'_> {
    pub(super) fn band(
        &mut self,
        mut band: xp_core::glyph::GlyphTarget,
        replay: bool,
        plan: *mut c_void,
    ) -> (Canvas<'_>, &[abi::Text; 4]) {
        band.orientation = 0;
        self.target.glyphs = band;
        self.facts.prepared = u8::from(plan.is_null());
        self.facts.replaying = u8::from(replay);
        (
            Canvas {
                target: self.target,
                services: self.services,
                cache: self.cache,
                facts: &self.facts,
                plan,
            },
            &self.labels,
        )
    }
}

/// The viewer records into a plan before its frame is installed. The frame
/// lends the space for the target, theme facts and physical order of the labels.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(super) struct Recording {
    target: Target,
    cache: bool,
    facts: Facts,
    labels: [abi::Text; 4],
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
impl Recording {
    #[inline(never)]
    pub(super) unsafe fn sample(
        out: &mut core::mem::MaybeUninit<Self>,
        clip: Rect,
        labels: impl FnOnce() -> [abi::Text; 4],
    ) -> &mut Self {
        let mut page = core::mem::MaybeUninit::uninit();
        let cache = crate::page_render::direct::xp_native_render_target(page.as_mut_ptr()) != 0;
        let mut target = page.assume_init();
        let mut facts = core::mem::MaybeUninit::uninit();
        (XP_BUTTON_HINTS.sample)(target.native, facts.as_mut_ptr());
        let facts = facts.assume_init();
        let g = &mut target.glyphs;
        let labels = facts.map(&labels(), g.orientation);
        turn_to_portrait(g, Some(clip));
        if cache {
            g.scanning = crate::font_runtime::scanning(target.fonts);
        }
        out.write(Self {
            target,
            cache,
            facts,
            labels,
        })
    }

    #[inline(never)]
    pub(super) unsafe fn paint(&mut self, services: &abi::Resources, plan: *mut c_void) {
        let mut canvas = Canvas {
            target: &mut self.target,
            services,
            cache: self.cache,
            facts: &self.facts,
            plan,
        };
        layout::<true>(&mut canvas, &self.labels, None, true);
    }
}

// Front buttons stay in portrait. Both the scene clip and an explicit override
// are logical, while the target dimensions are in native panel order.
fn turn_to_portrait(g: &mut GlyphTarget, clip: Option<Rect>) {
    let Clip {
        left,
        top,
        right,
        bottom,
    } = clip.map_or(g.clip, |r| {
        let left = i32::from(r.x);
        let top = i32::from(r.y);
        Clip {
            left,
            top,
            right: left + i32::from(r.w),
            bottom: top + i32::from(r.h),
        }
    });
    let (width, height) = (g.height, g.width);
    let (left, top, right, bottom) = match g.orientation {
        1 => (top, height - right, bottom, height - left),
        2 => (width - right, height - bottom, width - left, height - top),
        3 => (width - bottom, left, width - top, right),
        _ => (left, top, right, bottom),
    };
    g.clip = Clip {
        left,
        top,
        right,
        bottom,
    };
    g.orientation = 0;
}

impl Facts {
    pub(in crate::app) fn map(&self, labels: &[abi::Text], orientation: u8) -> [abi::Text; 4] {
        // Six-label keypads follow screen axes. Ordinary navigation only reverses page direction.
        let mut mapped = [abi::Text::from_bytes(&[]); 4];
        let rotation = if self.follow == 0 { 0 } else { orientation };
        let pair = if labels.len() == 6 && rotation & 1 != 0 {
            4
        } else {
            2
        };
        for (label, &button) in mapped.iter_mut().zip(&self.buttons) {
            if let Some(role) = self.roles.iter().position(|&id| id == button) {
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
        mapped
    }
}

// Keep the optional clip separate so a list footer can pass None in registers.
#[inline(never)]
pub(in crate::app) unsafe fn compose(
    canvas: &mut Canvas<'_>,
    labels: &[abi::Text],
    clip: Option<Rect>,
    physical_order: bool,
) {
    layout::<false>(canvas, labels, clip, physical_order);
}

// A viewer plan is recorded before the first band. It never consumes
// prepared glyphs, so the recorder does not need the prepared replay frame.
#[inline(always)]
unsafe fn layout<const RECORD: bool>(
    canvas: &mut Canvas<'_>,
    labels: &[abi::Text],
    clip: Option<Rect>,
    physical_order: bool,
) {
    let f = canvas.facts;
    if f.height == 0 {
        return;
    }
    let g = &mut canvas.target.glyphs;
    let ordered;
    let mapped = if physical_order {
        // The viewer lends the four physical labels for every plane.
        let Ok(physical) = <&[_; 4]>::try_from(labels) else {
            return;
        };
        physical
    } else {
        let orientation = g.orientation;
        turn_to_portrait(g, clip);
        ordered = f.map(labels, orientation);
        &ordered
    };
    // Only the viewer lends labels in physical order. Its recording pass
    // still needs every shape, including those outside the current strip.
    let viewer_band = !RECORD && physical_order && canvas.plan.is_null();
    let gray = g.plane != 0 && g.absolute == 0;
    let wide = g.height >= 528;
    let bottom = g.width as i16;
    let width = g.height as i16;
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
        3 if RECORD => {
            return canvas.group_layout::<true>(mapped, top, (width - 50) / 2, gray, false)
        }
        3 => return canvas.groups(mapped, top, (width - 50) / 2, gray, viewer_band),
        _ => return,
    };
    for (&x, &label) in xs.iter().zip(mapped) {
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
            canvas.shape(viewer_band, r, 0, 0, 0, 0);
            canvas.shape(
                viewer_band,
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
            canvas.shape(viewer_band, r, (!gray) as u8, 0, radius, 15);
            if gray {
                continue;
            }
            canvas.shape(
                viewer_band,
                r,
                0,
                1,
                radius,
                if radius == 0 { 15 } else { 3 },
            );
        }
        if label.len != 0 {
            if RECORD {
                canvas.draw_label::<true>(font, label, r);
            } else {
                canvas.label(font, label, r);
            }
        }
    }
}
impl Canvas<'_> {
    // End the exclusive pixel loan before any glyph or plan operation.
    #[inline(never)]
    unsafe fn shape(
        &self,
        viewer_band: bool,
        rect: Rect,
        paint: u8,
        width: u8,
        radius: u8,
        corners: u8,
    ) {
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
            if viewer_band {
                xp_ui::draw::replay_geometry(&mut strip, &cmd);
            } else {
                xp_ui::draw::geometry(&mut strip, &cmd);
            }
        }
    }
    #[inline(never)]
    unsafe fn groups(
        &self,
        labels: &[abi::Text; 4],
        y: i16,
        w: i16,
        gray: bool,
        viewer_band: bool,
    ) {
        self.group_layout::<false>(labels, y, w, gray, viewer_band);
    }

    #[inline(always)]
    unsafe fn group_layout<const RECORD: bool>(
        &self,
        labels: &[abi::Text; 4],
        y: i16,
        w: i16,
        gray: bool,
        viewer_band: bool,
    ) {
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
        self.shape(viewer_band, left, (!gray) as u8, 0, 0, 15);
        self.shape(viewer_band, right, (!gray) as u8, 0, 0, 15);
        if gray {
            return;
        }
        self.shape(viewer_band, left, 0, 2, 15, 15);
        let widths = [1, 3].map(|i| {
            if measure {
                self.services.text_width(labels[i], font, 0) as i16
            } else {
                0
            }
        });
        let draw = |text, rect| {
            if RECORD {
                self.draw_label::<true>(font, text, rect);
            } else {
                self.label(font, text, rect);
            }
        };
        // The left group's text may overlap the right border. Keep paint order.
        for (i, group) in [left, right].iter().enumerate() {
            if i == 1 {
                self.shape(viewer_band, *group, 0, 2, 15, 15);
            }
            let end = group.x + w - 16 - widths[i];
            let start = Rect {
                x: group.x + 16,
                y: top,
                w: 0,
                h: 0,
            };
            if i == 1 || labels[i * 2].len != 0 {
                draw(labels[i * 2], start);
            }
            draw(labels[i * 2 + 1], Rect { x: end, ..start });
        }
    }

    #[inline(never)]
    unsafe fn label(&self, font: i32, label: abi::Text, rect: Rect) {
        self.draw_label::<false>(font, label, rect);
    }

    #[inline(always)]
    unsafe fn draw_label<const RECORD: bool>(&self, font: i32, label: abi::Text, rect: Rect) {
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
        if !RECORD && self.facts.prepared != 0 {
            // The caller already set the portrait orientation and clip on this local loan.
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
    let labels = slice::from_raw_parts(labels, count);
    let mut canvas = Canvas {
        services,
        target,
        cache: true,
        plan,
        facts,
    };
    if plan.is_null() {
        compose(&mut canvas, labels, clip.as_ref().copied(), false);
    } else {
        layout::<true>(&mut canvas, labels, clip.as_ref().copied(), false);
    }
}
