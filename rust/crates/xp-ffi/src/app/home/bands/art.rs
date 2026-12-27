//! What Home shows behind each resource, and its artwork as operations of the plan.
use super::*;
use crate::{
    app::{
        abi,
        home::masks::Masks,
        home_platform::{ribbon_spans, XP_HOME_ICONS},
        home_thumbnail, icons,
        resources::Text,
        scene::list::target,
    },
    ui_plan,
};

/// Artwork of Home. Its operands survive the visit, except for the lent path of a cover.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Kind {
    /// The text is the base path and the value is the height of the thumbnail.
    Cover,
    /// A cover on a page whose monochrome bytes are inverted at transfer.
    InvertedCover,
    /// The value is the icon.
    Icon,
    Mask,
    Placeholder,
    Ribbon,
}

/// Put artwork into a leaf that a sleep copy can own.
#[inline(never)]
unsafe fn custom(frame: &PaintContext<'_>, kind: Kind, value: i32, text: abi::Text) -> Leaf {
    let screen = frame.state.layout.screen;
    Leaf::Custom(Custom {
        draw: detached,
        text,
        words: [
            kind as u32 | u32::from(target().glyphs.orientation) << 8 | (value as u32) << 16,
            u32::from(screen.w as u16) | u32::from(screen.h as u16) << 16,
        ],
    })
}

/// The operand behind a resource. None refuses the recording.
#[inline(never)]
pub(super) unsafe fn leaf(
    frame: &mut PaintContext<'_>,
    resource: u32,
    cut: *mut Command,
) -> Option<Leaf> {
    const NONE: abi::Text = abi::Text {
        data: ptr::null(),
        len: 0,
    };
    Some(match Resource::decode(resource)? {
        Resource::Text(id) => Leaf::Text(frame.text(id)?),
        Resource::Header => {
            let titled = frame.state.layout.continue_in_menu != 0;
            let book = frame.identities.first().filter(|_| titled);
            Leaf::Header(Header {
                cut,
                back: false,
                ..Header::titled(book.map_or(ptr::null(), |b| b.title.wire().data))
            })
        }
        Resource::Footer => Leaf::Footer {
            labels: frame.footer_labels().map(|t| t.text()),
            mapped: false,
        },
        Resource::Cover(i) => {
            let base = frame.state.covers.get(usize::from(i))?.wire();
            custom(
                frame,
                if frame.state.inverted {
                    Kind::InvertedCover
                } else {
                    Kind::Cover
                },
                view::thumbnail_height(frame.state.layout),
                base,
            )
        }
        Resource::MenuIcon(i) => {
            let key = *frame.state.texts.keys.get(usize::from(i))?;
            let icon = *[0, 1, 2, 3, 3, 4, 5].get(usize::from(key))?;
            custom(frame, Kind::Icon, icon, NONE)
        }
        Resource::CoverIcon => custom(frame, Kind::Icon, 6, NONE),
        Resource::MaskCorners => custom(frame, Kind::Mask, 0, NONE),
        Resource::Placeholder => custom(frame, Kind::Placeholder, 0, NONE),
        Resource::Ribbon => custom(frame, Kind::Ribbon, 0, NONE),
        _ => return None,
    })
}

/// Artwork without the masks of a visit. It reads the file of a cover again.
unsafe extern "C" fn detached(raw: *const c_void, plan: Raw, c: &Command, clip: Rect) -> bool {
    record(
        None,
        &*raw.cast::<Custom>(),
        &mut *plan.cast::<Plan>(),
        c,
        clip,
    )
}

/// Record one artwork. `live` lends the masks of the visit, so that only its first paint
/// reads a cover from the card.
#[inline(never)]
pub(super) unsafe fn record(
    live: Option<&mut Masks>,
    art: &Custom,
    plan: &mut Plan,
    c: &Command,
    clip: Rect,
) -> bool {
    const COVER: u8 = Kind::Cover as u8;
    const INVERTED_COVER: u8 = Kind::InvertedCover as u8;
    const ICON: u8 = Kind::Icon as u8;
    const MASK: u8 = Kind::Mask as u8;
    const PLACEHOLDER: u8 = Kind::Placeholder as u8;
    let [kind, orientation, ..] = art.words[0].to_le_bytes();
    let value = (art.words[0] >> 16) as i32;
    match kind {
        COVER | INVERTED_COVER => {
            return cover(
                live,
                art,
                value,
                plan,
                c,
                clip,
                (orientation, kind == INVERTED_COVER),
            )
        }
        MASK => return record_corners(plan, c.rect, clip, orientation),
        PLACEHOLDER => icons::placeholder_on(c.rect, ptr::from_mut(plan).cast()),
        ICON => {
            let Some(&bits) = XP_HOME_ICONS.get(value as usize) else {
                return false;
            };
            let image = ui_plan::Image {
                bits,
                rect: c.rect,
                width: 32,
                height: 32,
                mode: 0,
                rotation: 1,
                flags: 1,
            };
            let bounds = xp_core::glyph::Clip {
                left: clip.x.into(),
                top: clip.y.into(),
                right: i32::from(clip.x) + i32::from(clip.w),
                bottom: i32::from(clip.y) + i32::from(clip.h),
            };
            ui_plan::xp_ui_plan_image(plan, &image, bounds, orientation, true);
        }
        _ => ribbon(plan, c, clip, orientation),
    }
    ui_plan::xp_ui_plan_ready(plan)
}

unsafe fn cover(
    live: Option<&mut Masks>,
    art: &Custom,
    height: i32,
    plan: &mut Plan,
    c: &Command,
    clip: Rect,
    display: (u8, bool),
) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    let services = app.resources;
    let screen = Rect {
        x: 0,
        y: 0,
        w: art.words[1] as i16,
        h: (art.words[1] >> 16) as i16,
    };
    if let (Some(masks), Some(Resource::Cover(index))) = (live, Resource::decode(c.resource)) {
        let index = usize::from(index);
        if let Some((native, bits)) = masks.get(index, c.rect, clip) {
            let out = ui_plan::xp_ui_plan_stage_mask(plan, native, 3, false);
            if out.is_null() {
                return false;
            }
            ptr::copy_nonoverlapping(bits.as_ptr(), out, bits.len());
            return true;
        }
        let path = masks.path(index);
        if !path.is_empty() {
            let Some(mut bitmap) = Bitmap::open(path) else {
                return false;
            };
            return home_thumbnail::record(
                plan,
                &mut bitmap,
                c.rect,
                screen,
                clip,
                display,
                |native, bits| masks.save(index, c.rect, clip, native, bits),
            );
        }
    }
    let Some(base) = art.text.bytes().and_then(|b| Text::copy(b).ok()) else {
        return false;
    };
    let Some(path) = home_books::thumbnail(services, &base, height) else {
        return false;
    };
    let Some(mut bitmap) = Bitmap::open(&path) else {
        return false;
    };
    home_thumbnail::record(plan, &mut bitmap, c.rect, screen, clip, display, |_, _| {})
}

unsafe fn ribbon(plan: &mut Plan, c: &Command, clip: Rect, orientation: u8) {
    let bounds = xp_core::glyph::Clip {
        left: clip.x.into(),
        top: clip.y.into(),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    ribbon_spans(c.rect, |x, y, w| {
        ui_plan::xp_ui_plan_shape(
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
}

// One pair of disjoint masks per corner preserves the logical-coordinate dither phase.
unsafe fn record_corners(plan: &mut Plan, r: Rect, clip: Rect, orientation: u8) -> bool {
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
                let bits = ui_plan::xp_ui_plan_stage_mask(plan, rect, orientation, white);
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
