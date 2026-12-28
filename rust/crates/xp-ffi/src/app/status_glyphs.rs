//! Immutable glyphs for the battery and RTC formats.
extern crate alloc;
use crate::{app::stable_owner, font_registry::Owner};
use alloc::boxed::Box;
use core::{
    ffi::{c_char, CStr},
    ptr, slice,
};
use xp_core::{
    font::{raw::FontData, Font},
    glyph::{GlyphTarget, Surface},
    textm::to_pixel,
};

const CHARS: &[u8; 16] = b"0123456789%: APM";

fn index(b: u8) -> usize {
    match b {
        b'0'..=b'9' => usize::from(b - b'0'),
        b'%' => 10,
        b':' => 11,
        b' ' => 12,
        b'A' => 13,
        b'P' => 14,
        b'M' => 15,
        _ => unreachable!("RTC and percentage format alphabet"),
    }
}

struct Ink {
    width: u8,
    height: u8,
    left: i8,
    top: i8,
}
struct Digit {
    glyph: Ink,
    pixels: *const u8,
    steps: [i16; 16],
    two_bit: bool,
}

impl Digit {
    fn size(&self) -> usize {
        (usize::from(self.glyph.width) * usize::from(self.glyph.height)).div_ceil(if self.two_bit {
            4
        } else {
            8
        })
    }
}

pub(crate) struct Alphabet {
    digits: [Digit; 16],
    ascender: i32,
    pixels: alloc::vec::Vec<u8>,
}
impl Alphabet {
    // The clock and battery may change after the scan. Prepare the complete
    // alphabet and detach mutable bitmap bytes before releasing the font loan.
    pub(crate) unsafe fn from_fonts(fonts: *const Owner, id: i32) -> Option<Box<Self>> {
        Self::capture(fonts, id, false)
    }

    #[optimize(speed)]
    pub(crate) unsafe fn capture(fonts: *const Owner, id: i32, clock: bool) -> Option<Box<Self>> {
        #[cfg(all(
            feature = "sd-font-catalog",
            any(feature = "display-uc8253", feature = "app-test")
        ))]
        let fallback = (*fonts)
            .builtin_ui
            .iter()
            .find(|e| e.id != 0 && e.id == id)
            .and_then(|e| e.slot(0).read().as_ref());
        #[cfg(not(all(
            feature = "sd-font-catalog",
            any(feature = "display-uc8253", feature = "app-test")
        )))]
        let fallback: Option<&xp_core::font::raw::FontData> = None;
        #[cfg(feature = "sd-font-catalog")]
        if fallback.is_some() {
            crate::font_sd::resident(fonts, id, 0, CHARS.as_ptr(), CHARS.len(), false);
        }
        let data = Owner::data(fonts, id, 0).as_ref()?;
        if !data.groups.is_null() || data.vector_bitmap_handler.is_some() {
            return None;
        }
        Self::freeze(fonts, id, data, fallback, clock)
    }

    #[inline(always)]
    pub(crate) unsafe fn freeze(
        _fonts: *const Owner,
        _id: i32,
        data: &FontData,
        fallback: Option<&FontData>,
        _clock: bool,
    ) -> Option<Box<Self>> {
        #[cfg(all(feature = "sd-font-catalog", feature = "display-uc8253"))]
        let file = _clock && fallback.is_some() && (*(*_fonts).cache.get()).file_metrics();
        #[cfg(all(feature = "sd-font-catalog", feature = "display-uc8253"))]
        let style = data.glyph_miss_ctx.addr() & 3;
        let mut table = stable_owner::allocate(|p: *mut Self| {
            p.write_bytes(0, 1);
            ptr::addr_of_mut!((*p).pixels).write(alloc::vec::Vec::new());
            (*p).ascender = data.ascender;
        })?;
        let mut total = 0;
        for (i, &ch) in CHARS.iter().enumerate() {
            let cp = u32::from(ch);
            let resident = Font::new(data).glyph_index(cp);
            // The list borrows the current tables until binding. Consult the
            // full SD intervals before treating a resident miss as absent.
            #[cfg(all(feature = "sd-font-catalog", feature = "display-uc8253"))]
            let missing = if file && resident.is_none() && ch != b'%' {
                let sd = crate::font_sd::control(_fonts).face(_id)?;
                if sd.metric_offset(style, cp).is_some() {
                    Some(crate::font_sd::metrics::glyph(sd, style, cp)?.read())
                } else {
                    None
                }
            } else {
                None
            };
            #[cfg(not(all(feature = "sd-font-catalog", feature = "display-uc8253")))]
            let missing: Option<xp_core::font::raw::Glyph> = None;
            let (face, index, g) = if let Some(index) = resident {
                (data, Some(index), data.glyph_at(index))
            } else if let Some(g) = missing {
                (data, None, g)
            } else {
                let saved = fallback?;
                let index = Font::new(saved).glyph_index(cp)?;
                (saved, Some(index), saved.glyph_at(index))
            };
            let font = Font::new(face);
            let digit = &mut table.digits[i];
            digit.two_bit = face.is2_bit;
            digit.glyph = Ink {
                width: g.width,
                height: g.height,
                left: g.left.try_into().ok()?,
                top: g.top.try_into().ok()?,
            };
            let bytes = digit.size();
            if bytes > usize::from(g.data_length) {
                return None;
            }
            digit.pixels = if bytes == 0 {
                ptr::NonNull::<u8>::dangling().as_ptr()
            } else if index.is_none() {
                ptr::null() // Filled directly in the detached buffer below.
            } else if !face.glyph_miss_ctx.is_null() {
                #[cfg(not(feature = "sd-font-catalog"))]
                return None;
                #[cfg(feature = "sd-font-catalog")]
                {
                    let sd = crate::font_sd::control(_fonts).face(_id)?;
                    sd.screen_glyph_bitmap(
                        face.glyph_miss_ctx.addr() & 3,
                        face,
                        face.record(index?).cast(),
                    )?
                }
            } else {
                if face.bitmap.is_null() {
                    return None;
                }
                face.bitmap.add(g.data_offset as usize)
            };
            total += bytes;
            for (j, &next) in CHARS.iter().enumerate() {
                if font.ligature(ch.into(), next.into()) != 0 {
                    return None;
                }
                let kern = font.kerning(ch.into(), next.into())?;
                digit.steps[j] = to_pixel(i32::from(g.advance_x) + i32::from(kern))
                    .try_into()
                    .ok()?;
            }
        }
        if fallback.is_some() {
            table.pixels.try_reserve_exact(total).ok()?;
            for (&_ch, digit) in CHARS.iter().zip(&table.digits) {
                if digit.pixels.is_null() {
                    #[cfg(all(feature = "sd-font-catalog", feature = "display-uc8253"))]
                    {
                        let start = table.pixels.len();
                        table.pixels.resize(start + digit.size(), 0);
                        crate::font_sd::metrics::clock_pixels(
                            crate::font_sd::control(_fonts).face(_id)?,
                            style,
                            _ch.into(),
                            &mut table.pixels[start..],
                        )?;
                        continue;
                    }
                    #[cfg(not(all(feature = "sd-font-catalog", feature = "display-uc8253")))]
                    return None;
                }
                table
                    .pixels
                    .extend_from_slice(slice::from_raw_parts(digit.pixels, digit.size()));
            }
            let mut start = 0;
            for digit in &mut table.digits {
                digit.pixels = table.pixels.as_ptr().add(start);
                start += digit.size();
            }
        }
        Some(table)
    }
    fn label(&self, text: &[u8], mut glyph: impl FnMut(&Digit, &Ink, i32)) -> i32 {
        let (mut min, mut max, mut x) = (0, 0, 0);
        let mut prev: Option<&Digit> = None;
        for &ch in text.iter().take_while(|&&b| b != 0) {
            let i = index(ch);
            if let Some(p) = prev {
                x += i32::from(p.steps[i]);
            }
            let digit = &self.digits[i];
            let g = &digit.glyph;
            let left = x + i32::from(g.left);
            min = left.min(min);
            max = (left + i32::from(g.width)).max(max);
            glyph(digit, g, left);
            prev = Some(digit);
        }
        max - min
    }
    pub(crate) fn width(&self, text: &[u8]) -> i32 {
        self.label(text, |_, _, _| {})
    }
    fn ink_bounds(&self, text: &[u8]) -> (i32, i32, i32) {
        let mut top = i32::MAX;
        let mut bottom = i32::MIN;
        let width = self.label(text, |_, glyph, _| {
            if glyph.height != 0 {
                let y = self.ascender - i32::from(glyph.top);
                top = top.min(y);
                bottom = bottom.max(y + i32::from(glyph.height));
            }
        });
        (width, top, bottom)
    }
    pub(crate) fn ink(&self, text: &[u8]) -> (i32, i32) {
        let (_, top, bottom) = self.ink_bounds(text);
        (top, bottom.max(0) - top)
    }
    pub(crate) fn vertical_bounds(&self) -> (i32, i32) {
        let (_, top, bottom) = self.ink_bounds(CHARS);
        (top, bottom)
    }
    pub(crate) fn tallest_ink(&self) -> i32 {
        self.ink(CHARS).1
    }
    // Largest possible ink width for a label with at most this many ASCII characters.
    pub(crate) fn max_width(&self, len: i32) -> i32 {
        let mut step = 0;
        let (mut left, mut right) = (0, 0);
        for digit in &self.digits {
            step = step.max(i32::from(*digit.steps.iter().max().unwrap()));
            let g = &digit.glyph;
            left = left.min(i32::from(g.left));
            right = right.max(i32::from(g.left) + i32::from(g.width));
        }
        step * (len - 1) + right - left
    }

    pub(crate) fn placements(
        &self,
        x: i32,
        y: i32,
        text: &[u8],
        mut place: impl FnMut(i32, i32, *const u8, u8, u8, bool),
    ) {
        self.label(text, |digit, g, left| {
            if g.width != 0 && g.height != 0 {
                place(
                    x + left,
                    y + self.ascender - i32::from(g.top),
                    digit.pixels,
                    g.width,
                    g.height,
                    digit.two_bit,
                );
            }
        });
    }
    pub(crate) fn draw(&self, surface: &mut Surface<'_>, x: i32, y: i32, text: &[u8]) {
        self.label(text, |digit, g, left| {
            let bytes = unsafe { slice::from_raw_parts(digit.pixels, digit.size()) };
            surface.draw_bitmap_at(
                bytes,
                (x + left) as i16,
                (y + self.ascender - i32::from(g.top)) as i16,
                g.width,
                g.height,
                digit.two_bit,
            );
        });
    }
}

#[no_mangle]
unsafe extern "C" fn xp_ui_status_glyphs(fonts: *const Owner, font: i32) -> *mut Alphabet {
    Alphabet::from_fonts(fonts, font).map_or(ptr::null_mut(), Box::into_raw)
}

#[no_mangle]
unsafe extern "C" fn xp_ui_status_glyphs_drop(alphabet: *mut Alphabet) {
    if !alphabet.is_null() {
        drop(Box::from_raw(alphabet));
    }
}

#[repr(C)]
struct InkBounds {
    width: i16,
    top: i16,
    height: i16,
}

#[no_mangle]
unsafe extern "C" fn xp_ui_status_ink(alphabet: &Alphabet, value: *const c_char) -> InkBounds {
    let (width, top, bottom) = alphabet.ink_bounds(CStr::from_ptr(value).to_bytes());
    InkBounds {
        width: width as i16,
        top: top as i16,
        height: bottom.saturating_sub(top).max(0) as i16,
    }
}

#[no_mangle]
unsafe extern "C" fn xp_ui_status_draw(
    alphabet: &Alphabet,
    value: *const c_char,
    target: &GlyphTarget,
    x: i32,
    y: i32,
) {
    let pixels = slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
    if let Some(mut surface) = Surface::new(target, pixels) {
        alphabet.draw(&mut surface, x, y, CStr::from_ptr(value).to_bytes());
    }
}

// The SDK's icon-style header emits a box, nub, fill, optional flash bolt and two sensor labels.
#[cfg(feature = "display-uc8253")]
mod header {
    use super::*;
    use crate::ui_plan::{Image, Plan, Signature};
    use core::mem::size_of;
    use xp_core::{glyph::Clip, strip::Strip};
    use xp_ui::scene::{Command, Rect};

    #[derive(Clone, Copy)]
    struct Placement {
        x: i16,
        y: i16,
        width: u8,
        height: u8,
        two_bit: bool,
        bits: *const u8,
    }
    struct Slots {
        shapes: [Command; 3],
        shapes_used: usize,
        image: Option<Image>,
        digits: [Placement; 14],
        digits_used: usize,
        selected: u32,
        header: u16,
    }
    impl Slots {
        unsafe fn paint(owner: *mut (), target: &GlyphTarget, bytes: &mut [u8]) {
            let s = &*owner.cast::<Self>();
            for shape in &s.shapes[..s.shapes_used] {
                let mut strip = Strip::new(ptr::read(target), bytes).unwrap();
                xp_ui::draw::replay_geometry(&mut strip, shape);
            }
            if let Some(image) = s.image {
                crate::ui_plan::draw_image(image, target, bytes);
            }
            let mut surface = Surface::from_validated(target, bytes);
            for d in &s.digits[..s.digits_used] {
                let bits =
                    usize::from(d.width) * usize::from(d.height) * (1 + usize::from(d.two_bit));
                surface.draw_bitmap_at(
                    slice::from_raw_parts(d.bits, bits.div_ceil(8)),
                    d.x,
                    d.y,
                    d.width,
                    d.height,
                    d.two_bit,
                );
            }
        }
        unsafe fn signature(owner: *const (), hash: &mut Signature) {
            let s = &*owner.cast::<Self>();
            hash.bytes(&[
                s.shapes_used as u8,
                s.image.is_some() as u8,
                s.digits_used as u8,
            ]);
            for c in &s.shapes[..s.shapes_used] {
                hash.rect(c.rect);
                hash.bytes(&[c.kind, c.paint, c.width, c.radius, c.corners]);
            }
            if let Some(image) = s.image {
                hash.rect(image.rect);
                hash.bytes(&image.width.to_le_bytes());
                hash.bytes(&image.height.to_le_bytes());
                hash.bytes(&[image.mode, image.rotation, image.flags]);
                for row in 0..usize::from(image.height) {
                    hash.coverage(
                        image.bits.add(row * usize::from(image.width).div_ceil(8)),
                        usize::from(image.width),
                    );
                }
            }
            for d in &s.digits[..s.digits_used] {
                hash.bytes(&d.x.to_le_bytes());
                hash.bytes(&d.y.to_le_bytes());
                hash.bytes(&[d.width, d.height, d.two_bit as u8]);
                hash.coverage(
                    d.bits,
                    usize::from(d.width) * usize::from(d.height) * (1 + usize::from(d.two_bit)),
                );
            }
        }
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_slots(
        plan: &mut Plan,
        bounds: Rect,
        clip: Clip,
        orientation: u8,
        workspace: usize,
    ) -> *mut Slots {
        let mut create = || {
            let owner = stable_owner::allocate(|p: *mut Slots| {
                ptr::addr_of_mut!((*p).shapes).write([Command::default(); 3]);
                ptr::addr_of_mut!((*p).digits).write_bytes(0, 1);
                ptr::addr_of_mut!((*p).image).write(None);
                ptr::addr_of_mut!((*p).shapes_used).write(0);
                ptr::addr_of_mut!((*p).digits_used).write(0);
                ptr::addr_of_mut!((*p).selected).write(u32::MAX);
                ptr::addr_of_mut!((*p).header).write(0);
            })?;
            let charge = workspace.checked_add(size_of::<Alphabet>() + 8)?;
            let p = plan.layer(
                owner,
                charge,
                bounds,
                clip,
                orientation,
                Slots::paint,
                Slots::signature,
            )?;
            (*p).header = plan.last_header();
            Some(p)
        };
        create().unwrap_or(ptr::null_mut())
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_begin(plan: &mut Plan, slots: *mut Slots, key: u32) -> u16 {
        if plan.has_group(ptr::addr_of!((*slots).selected), key) {
            return u16::MAX - 1;
        }
        plan.begin_group(ptr::addr_of!((*slots).selected), key)
            .unwrap_or(u16::MAX)
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_end(plan: &mut Plan, start: u16) -> bool {
        plan.end_group(start).is_some()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_finish(plan: &mut Plan, slots: &Slots) -> bool {
        plan.move_to_end(slots.header).is_some()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_select(slots: &mut Slots, key: u32) {
        slots.selected = key;
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_shape(slots: &mut Slots, c: &Command) {
        slots.shapes[slots.shapes_used] = *c;
        slots.shapes_used += 1;
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_image(slots: &mut Slots, image: &Image) {
        slots.image = Some(*image);
    }
    #[no_mangle]
    unsafe extern "C" fn xp_ui_header_label(
        slots: &mut Slots,
        a: &Alphabet,
        x: i32,
        y: i32,
        value: *const c_char,
    ) {
        a.placements(
            x,
            y,
            CStr::from_ptr(value).to_bytes(),
            |x, y, bits, width, height, two_bit| {
                slots.digits[slots.digits_used] = Placement {
                    x: x as i16,
                    y: y as i16,
                    bits,
                    width,
                    height,
                    two_bit,
                };
                slots.digits_used += 1;
            },
        );
    }
}
