use super::*;
use crate::app::{abi, resources::Text};
use core::ffi::CStr;

#[derive(Clone, Copy)]
#[repr(u8)]
enum Kind {
    Cover,
    Icon,
    Mask,
    Placeholder,
    Ribbon,
}

#[repr(C)]
struct Art {
    services: *const abi::Resources,
    value: i32,
    kind: Kind,
}

#[no_mangle]
unsafe extern "C" fn xp_app_home_sleep_operand(
    ctx: *mut c_void,
    cmd: *const Command,
    leaf: *mut Leaf,
    art: *mut Art,
) -> u8 {
    let bindings = unsafe { &*ctx.cast::<Bindings>() };
    let frame = unsafe { &mut *bindings.source.cast::<PaintContext>() };
    let (kind, value) = match Resource::decode(unsafe { (*cmd).resource }) {
        Some(Resource::Cover(i)) => {
            let Some(base) = frame.state.covers.get(usize::from(i)) else {
                return 0;
            };
            unsafe {
                (*leaf).text = base.wire().data.cast();
            }
            (Kind::Cover, view::thumbnail_height(frame.state.layout))
        }
        Some(Resource::MenuIcon(i)) => {
            let Some(&key) = frame.state.texts.keys.get(usize::from(i)) else {
                return 0;
            };
            let Some(&icon) = [0, 1, 2, 3, 3, 4, 5].get(usize::from(key)) else {
                return 0;
            };
            (Kind::Icon, icon)
        }
        Some(Resource::CoverIcon) => (Kind::Icon, 6),
        Some(Resource::MaskCorners) => (Kind::Mask, 0),
        Some(Resource::Placeholder) => (Kind::Placeholder, 0),
        Some(Resource::Ribbon) => (Kind::Ribbon, 0),
        Some(Resource::Text(id)) => {
            let Some(text) = frame.text(id) else { return 0 };
            (*leaf).text = text.data.cast();
            return 1;
        }
        Some(Resource::Header) => {
            (*leaf).text = if frame.state.layout.continue_in_menu != 0 {
                frame
                    .identities
                    .first()
                    .map_or(ptr::null(), |b| b.title.wire().data.cast())
            } else {
                ptr::null()
            };
            return 2;
        }
        Some(Resource::Footer) => {
            (*leaf).labels = frame.footer_labels().map(|t| t.text().data.cast());
            return 4;
        }
        _ => return 0,
    };
    unsafe {
        art.write(Art {
            services: frame.services,
            kind,
            value,
        })
    };
    3
}

unsafe extern "C" fn paint_art(
    owner: *mut c_void,
    _: *const GlyphTarget,
    c: *const Command,
    _: Rect,
) {
    let art = unsafe { &*owner.cast::<Art>() };
    let services = unsafe { &*art.services };
    let rect = unsafe { (*c).rect };
    match art.kind {
        Kind::Icon => unsafe { (services.icon_draw)(art.value as u8, rect) },
        Kind::Mask => unsafe { (services.rounded_mask)(rect, 18, 2) },
        _ => {}
    }
}

// One pair of disjoint masks per corner preserves the logical-coordinate dither phase.
unsafe fn record_corners(
    plan: &mut crate::ui_plan::Plan,
    r: Rect,
    clip: Rect,
    orientation: u8,
) -> bool {
    const R: i32 = 18;
    for flip_y in [false, true] {
        for flip_x in [false, true] {
            let x0 = i32::from(r.x) + if flip_x { i32::from(r.w) - R } else { 0 };
            let y0 = i32::from(r.y) + if flip_y { i32::from(r.h) - R } else { 0 };
            let left = x0.max(i32::from(clip.x));
            let top = y0.max(i32::from(clip.y));
            let right = (x0 + R).min(i32::from(clip.x) + i32::from(clip.w));
            let bottom = (y0 + R).min(i32::from(clip.y) + i32::from(clip.h));
            if right <= left || bottom <= top {
                continue;
            }
            let rect = Rect {
                x: left as i16,
                y: top as i16,
                w: (right - left) as i16,
                h: (bottom - top) as i16,
            };
            let stride = (rect.w as usize).div_ceil(8);
            for white in [false, true] {
                let bits = crate::ui_plan::xp_ui_plan_stage_mask(plan, rect, orientation, white);
                if bits.is_null() {
                    return false;
                }
                for y in top..bottom {
                    for x in left..right {
                        let dx = if flip_x { x - x0 } else { R - 1 - (x - x0) };
                        let dy = if flip_y { y - y0 } else { R - 1 - (y - y0) };
                        if dx * dx + dy * dy > (R - 1) * (R - 1)
                            && white != (x % 2 == 0 && y % 2 == 0)
                        {
                            *bits.add((y - top) as usize * stride + (x - left) as usize / 8) |=
                                0x80 >> ((x - left) % 8);
                        }
                    }
                }
            }
        }
    }
    true
}

#[no_mangle]
unsafe extern "C" fn xp_app_home_record_art(
    ctx: *mut c_void,
    art: &Art,
    base: *const c_char,
    screen: Rect,
    c: &Command,
    clip: Rect,
    plan: &mut crate::ui_plan::Plan,
    orientation: u8,
) -> bool {
    let services = &*art.services;
    match art.kind {
        Kind::Cover => {
            if base.is_null() {
                return false;
            }
            if let (Some(bindings), Some(Resource::Cover(index))) = (
                ctx.cast::<Bindings>().as_mut().filter(|b| b.live),
                Resource::decode(c.resource),
            ) {
                let state = &mut (*bindings.source.cast::<PaintContext>()).state;
                let masks = &mut state.masks;
                let index = usize::from(index);
                if let Some((native, bits)) = masks.get(index, c.rect, clip) {
                    let out = crate::ui_plan::xp_ui_plan_stage_mask(plan, native, 3, false);
                    if out.is_null() {
                        return false;
                    }
                    ptr::copy_nonoverlapping(bits.as_ptr(), out, bits.len());
                    return true;
                }
                let path = masks.path(index);
                if !path.is_empty() {
                    let Some(mut bitmap) = Bitmap::open(services, path) else {
                        return false;
                    };
                    return crate::app::home_thumbnail::record(
                        plan,
                        &mut bitmap,
                        c.rect,
                        screen,
                        clip,
                        orientation,
                        |native, bits| masks.save(index, c.rect, clip, native, bits),
                    );
                }
            }
            let Ok(base) = Text::copy(CStr::from_ptr(base).to_bytes()) else {
                return false;
            };
            let Some(path) = home_books::thumbnail(services, &base, art.value) else {
                return false;
            };
            let Some(mut bitmap) = Bitmap::open(services, &path) else {
                return false;
            };
            crate::app::home_thumbnail::record(
                plan,
                &mut bitmap,
                c.rect,
                screen,
                clip,
                orientation,
                |_, _| {},
            )
        }
        Kind::Placeholder => {
            crate::app::icons::placeholder_on(c.rect, ptr::from_mut(plan).cast());
            crate::ui_plan::xp_ui_plan_ready(plan)
        }
        Kind::Mask => record_corners(plan, c.rect, clip, orientation),
        Kind::Ribbon => {
            let bounds = xp_core::glyph::Clip {
                left: clip.x.into(),
                top: clip.y.into(),
                right: i32::from(clip.x) + i32::from(clip.w),
                bottom: i32::from(clip.y) + i32::from(clip.h),
            };
            ribbon_spans(c.rect, |x, y, w| {
                crate::ui_plan::xp_ui_plan_shape(
                    plan,
                    &Command {
                        rect: Rect {
                            x: x as i16,
                            y: y as i16,
                            w: w as i16,
                            h: 1,
                        },
                        paint: c.paint,
                        ..Command::default()
                    },
                    bounds,
                    orientation,
                );
            });
            crate::ui_plan::xp_ui_plan_ready(plan)
        }
        _ => {
            paint_art(ptr::from_ref(art).cast_mut().cast(), ptr::null(), c, clip);
            crate::ui_plan::xp_ui_plan_ready(plan)
        }
    }
}
