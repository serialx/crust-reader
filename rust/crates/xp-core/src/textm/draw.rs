#![forbid(unsafe_code)]
//! Streaming glyph placements. Bitmap ownership and rasterization stay with the caller.
use super::{
    apply_ligatures, glyph_metrics, scaled, to_pixel, tracking_between, FontFace, Glyph,
    SMALL_CAPS, SUB, SUP,
};
use crate::{
    bidi,
    text::{combining, small_caps_upper},
};

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Placement {
    pub codepoint: u32,
    pub glyph: *const core::ffi::c_void,
    pub x: i32,
    pub y: i32,
    pub scale_num: u8,
    pub scale_den: u8,
}

// Keep the glyph walker off its caller's stack while acquiring visual text.
#[cfg_attr(target_arch = "riscv32", inline(never))]
#[optimize(speed)]
pub fn walk(
    face: &mut impl FontFace,
    text: impl Iterator<Item = u32> + Clone,
    style: u8,
    tracking: i8,
    rotated: bool,
    emit: &mut impl FnMut(Placement),
) {
    walk_glyphs(face, text, style, tracking, rotated, emit)
}

#[optimize(speed)]
pub fn walk_glyphs(
    face: &mut impl FontFace,
    text: impl Iterator<Item = u32> + Clone,
    style: u8,
    tracking: i8,
    rotated: bool,
    emit: &mut impl FnMut(Placement),
) {
    walk_pair(
        face,
        None,
        text,
        style,
        tracking,
        rotated,
        &mut |_| {},
        &mut |p, _| emit(p),
    )
}

#[optimize(speed)]
pub fn walk_pair<F: FontFace>(
    primary: &mut F,
    mut companion: Option<&mut F>,
    mut text: impl Iterator<Item = u32> + Clone,
    style: u8,
    tracking: i8,
    rotated: bool,
    select: &mut impl FnMut(bool),
    emit: &mut impl FnMut(Placement, bool),
) {
    let mut previous_small = false;
    let mut selected = false;
    let mut pending = super::Pending::default();
    let mut cursor = 0i32;
    let mut base = Glyph::default();
    let mut previous = 0;
    let mut advance = 0;
    while let Some(cp) = text.next() {
        if cp == 0 {
            break;
        }
        // Like dimensions_until, skip both position and mark checks below U+0300.
        if cp >= 0x300 && pending.consume(cp) {
            continue;
        }
        if cp >= 0x300 && (combining(cp) || bidi::is_transparent_mark(cp)) {
            if selected {
                select(false);
                selected = false;
            }
            let face = &mut *primary;
            // A missing mark must not paint the replacement glyph over its base.
            if !face.has_codepoint(cp, style) {
                continue;
            }
            let Some(mark) = face.glyph(cp, style) else {
                continue;
            };
            let shift = match cp {
                0x05b9 | 0x05c2 => 0,
                0x05c1 => i32::from(base.width) - i32::from(mark.width),
                _ => i32::from(base.width) / 2 - i32::from(mark.width) / 2,
            };
            let native = matches!(cp, 0x05bc | 0x05ba | 0x05c1 | 0x05b9 | 0x05c2);
            let bottom = i32::from(mark.top) - i32::from(mark.height);
            let raise = if !native && bottom > 0 {
                (1 - (bottom - i32::from(base.top))).max(0)
            } else {
                0
            };
            let along = cursor + i32::from(base.left) + shift - i32::from(mark.left);
            emit(
                Placement {
                    codepoint: cp,
                    glyph: face.glyph_pointer(cp),
                    x: if rotated { -raise } else { along },
                    y: if rotated { -along } else { -raise },
                    scale_num: 1,
                    scale_den: 1,
                },
                false,
            );
            continue;
        }
        let upper = if !rotated && style & SMALL_CAPS != 0 {
            small_caps_upper(cp)
        } else {
            cp
        };
        let alternate = upper != cp && companion.is_some();
        if alternate != selected {
            select(alternate);
            selected = alternate;
        }
        let face = if alternate {
            companion.as_deref_mut().unwrap()
        } else {
            &mut *primary
        };
        let mapped = if !rotated && style & SMALL_CAPS != 0 {
            upper
        } else {
            apply_ligatures(face, cp, &mut text, style)
        };
        if previous != 0 {
            let kern = if previous_small == alternate {
                super::pair_kern(face, previous, mapped, style)
            } else {
                0
            };
            cursor += to_pixel(advance + kern)
                + if rotated {
                    0
                } else {
                    tracking_between(previous, mapped, tracking)
                };
        }
        base = if matches!(mapped, 0x2588 | 0x25a0) {
            glyph_metrics(face, mapped, style)
        } else {
            face.glyph(mapped, style)
        }
        .unwrap_or_default();
        let (num, den) = if !rotated && style & (SUP | SUB) != 0 {
            (1, 2)
        } else if upper != cp && !alternate {
            (3, 4)
        } else {
            (1, 1)
        };
        let position = core::mem::take(&mut pending);
        let own = position.advance.unwrap_or(i32::from(base.advance));
        advance = if rotated {
            own
        } else {
            scaled(own, style, upper != cp && !alternate)
        };
        emit(
            Placement {
                codepoint: mapped,
                glyph: face.glyph_pointer(mapped),
                x: if rotated {
                    position.dy
                } else {
                    cursor + position.dx / i32::from(den)
                },
                y: if rotated {
                    -cursor - position.dx
                } else {
                    position.dy / i32::from(den)
                },
                scale_num: num,
                scale_den: den,
            },
            alternate,
        );
        previous_small = alternate;
        previous = mapped;
    }
}
