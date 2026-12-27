//! X3 placements. An admitted text turn retains resolved bitmap spans under its font pin.
use super::*;
use crate::placement::{Bitmap, PaintKind, Position};
use crate::{
    app::{abi, resources::Buffer},
    font_registry::{self, Owner},
};
use core::{cell::Cell, ffi::c_void, sync::atomic::Ordering};
use xp_core::{
    font::Font,
    glyph::{Clip, Draw},
};

#[derive(Clone, Copy)]
#[repr(C)]
struct Entry {
    cp: u32,
    x: i16,
    y: i16,
    next: u16,
    style: u8,
    font: u8,
}
const NONE: u16 = u16::MAX;
const SCALE: u16 = NONE - 1;
const CAPACITY: usize = 1024;
const _: () = assert!(core::mem::size_of::<Entry>() == 12);

#[derive(Clone, Copy)]
#[repr(C)]
struct FrozenGlyph {
    bits: *const u8,
    left: i16,
    top: i16,
    width: u8,
    height: u8,
    link: u16,
}
const TWO_BIT: u16 = 1 << 15;
const LAST: u16 = TWO_BIT - 1;
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<FrozenGlyph>() == 12);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Records {
    Buffered,
    Linked,
    NeedsPacked,
    Packed,
    Mixed,
}

const FONT_SLOTS: usize = 8;
const RECORD_BYTES: usize = CAPACITY * core::mem::size_of::<Entry>();
const INDEX_OFFSET: usize = RECORD_BYTES + FONT_SLOTS * core::mem::size_of::<i32>();
pub(crate) const PLAN_BYTES: usize = INDEX_OFFSET + core::mem::size_of::<Index>();

pub(crate) struct GrayPlan {
    storage: Buffer,
}
// Keep the list index in the plan allocation. Buffered image renders never need it.
struct Index {
    heads: [u16; 7],
    tails: [u16; 7],
    descriptors: usize,
    count: usize,
    valid: Cell<bool>,
    partial: Cell<bool>,
    records: Records,
    capacity_exceeded: bool,
    captured: u32,
    body_bottom: i32,
}
impl GrayPlan {
    pub(crate) fn new(resources: &'static abi::Resources) -> Option<Self> {
        let storage = Buffer::allocate(resources, abi::MEMORY_DEFAULT, PLAN_BYTES)?;
        unsafe {
            storage
                .as_ptr()
                .add(INDEX_OFFSET)
                .cast::<Index>()
                .write(Index {
                    heads: [NONE; 7],
                    tails: [NONE; 7],
                    descriptors: 0,
                    count: 0,
                    valid: Cell::new(false),
                    partial: Cell::new(false),
                    records: Records::Buffered,
                    capacity_exceeded: false,
                    captured: 0,
                    body_bottom: 0,
                });
        }
        Some(Self { storage })
    }
    fn index(&self) -> &Index {
        unsafe { &*self.storage.as_ptr().add(INDEX_OFFSET).cast::<Index>() }
    }
    fn index_mut(&mut self) -> &mut Index {
        unsafe { &mut *self.storage.as_ptr().add(INDEX_OFFSET).cast::<Index>() }
    }
    // A frozen plan can skip a missing item. A buffered pass must fall back as a unit.
    pub(super) fn reject_item(&self) {
        let index = self.index();
        if matches!(index.records, Records::Buffered | Records::NeedsPacked)
            || index.capacity_exceeded
        {
            index.valid.set(false);
        } else {
            index.partial.set(true);
        }
    }
    pub(crate) fn partial(&self) -> bool {
        self.index().partial.get()
    }
    pub(super) fn buffered(&self) -> bool {
        self.index().records == Records::Buffered
    }
    pub(crate) fn capacity_exceeded(&self) -> bool {
        self.index().capacity_exceeded
    }
    pub(crate) fn valid(&self) -> bool {
        self.index().valid.get()
    }
    pub(crate) fn freeze_bitmaps(&mut self) {
        self.index_mut().records = Records::Linked;
    }

    pub(crate) fn freeze_image_page(&mut self) {
        self.index_mut().records = Records::Mixed;
    }

    #[inline(never)]
    pub(super) fn image(
        &mut self,
        page: page::Page<'_>,
        index: u16,
        target: &xp_core::glyph::GlyphTarget,
        x: i32,
        y: i32,
    ) {
        if !self.valid() {
            return;
        }
        if self.index().records != Records::Mixed {
            // A text-only retry retains the image outline without allocating placements.
            if self.use_packed() {
                if let Ok((_, _, w, h)) = page.element(index).and_then(|e| e.image()) {
                    let (w, h) = (i32::from(w), i32::from(h));
                    self.rect(target, x, y, w, 1, false);
                    self.rect(target, x, y + h - 1, w, 1, false);
                    self.rect(target, x, y, 1, h, false);
                    self.rect(target, x + w - 1, y, 1, h, false);
                }
            }
            return;
        }
        let count = self.index().count;
        if (count + 1) * core::mem::size_of::<Position>()
            + self.index().descriptors * core::mem::size_of::<Bitmap>()
            > RECORD_BYTES
        {
            self.index_mut().capacity_exceeded = true;
            self.reject_item();
            return;
        }
        // A sentinel partitions the packed glyph runs without borrowing image memory.
        unsafe {
            self.storage
                .as_ptr()
                .cast::<Position>()
                .add(count)
                .write(Position {
                    left: 0,
                    top: 0,
                    glyph: NONE,
                });
        }
        self.index_mut().count += 1;
    }

    pub(crate) fn retry_packed(&mut self) -> bool {
        let index = self.index_mut();
        if index.records != Records::NeedsPacked
            && !(index.capacity_exceeded && index.records == Records::Linked)
        {
            return false;
        }
        index.records = Records::Packed;
        index.count = 0;
        index.descriptors = 0;
        index.capacity_exceeded = false;
        index.partial.set(false);
        index.body_bottom = 0;
        index.valid.set(false);
        true
    }
    pub(crate) unsafe fn current(&self, owner: *const Owner) -> bool {
        self.valid()
            && (*(*owner).registry.generation).load(Ordering::Acquire) == self.index().captured
    }
    pub(crate) fn body_bottom(&self) -> i32 {
        self.index().body_bottom
    }
    #[optimize(speed)]
    pub(super) unsafe fn add(
        &mut self,
        paint: &GlyphPaint,
        font: i32,
        style: u8,
        p: textm::draw::Placement,
    ) {
        if !self.index().valid.get() {
            return;
        }
        if p.glyph.is_null() {
            self.reject_item();
            return;
        }
        if p.scale_num != p.scale_den {
            self.add_coverage(paint, p);
            return;
        }
        let glyph = (*paint.source.font).decode(p.glyph);
        if glyph.width == 0 || glyph.height == 0 {
            return;
        }
        let Some(bits) = paint.source.resolve_record(p.glyph) else {
            self.reject_item();
            return;
        };
        let (Ok(x), Ok(y)) = (i16::try_from(paint.x + p.x), i16::try_from(paint.y + p.y)) else {
            self.reject_item();
            return;
        };
        let left = i32::from(x) + i32::from(glyph.left);
        let top = i32::from(y) - i32::from(glyph.top);
        self.index_mut().body_bottom = self.index().body_bottom.max(top + i32::from(glyph.height));
        let (start, end) = xp_core::strip::row_bounds(
            &paint.target,
            Clip {
                left,
                top,
                right: left + i32::from(glyph.width),
                bottom: top + i32::from(glyph.height),
            },
        );
        let entries = self.storage.as_ptr().cast::<Entry>();
        let start = start.clamp(0, 528);
        let end = end.clamp(0, 528);
        if start >= end {
            return;
        }
        if self.index().records != Records::Buffered {
            let (Ok(left), Ok(top)) = (left.try_into(), top.try_into()) else {
                self.reject_item();
                return;
            };
            let format = if (*paint.source.font).is2_bit {
                TWO_BIT
            } else {
                0
            };
            if matches!(self.index().records, Records::Packed | Records::Mixed) {
                self.add_packed(
                    left,
                    top,
                    Bitmap {
                        bits: bits.data,
                        width: glyph.width,
                        height: glyph.height,
                        two_bit: format == TWO_BIT,
                        kind: PaintKind::Bitmap,
                    },
                );
                return;
            }
            let record = FrozenGlyph {
                bits: bits.data,
                left,
                top,
                width: glyph.width,
                height: glyph.height,
                link: format | LAST,
            };
            let records = self.storage.as_ptr().cast::<FrozenGlyph>();
            for strip in start / 80..(end + 79) / 80 {
                let n = self.index().count;
                if n >= RECORD_BYTES / core::mem::size_of::<FrozenGlyph>() {
                    self.index_mut().capacity_exceeded = true;
                    self.reject_item();
                    return;
                }
                let i = strip as usize;
                let prev = self.index().tails[i];
                records.add(n).write(record);
                if prev == NONE {
                    self.index_mut().heads[i] = n as u16;
                } else {
                    let link = &mut (*records.add(usize::from(prev))).link;
                    *link = (*link & TWO_BIT) | n as u16;
                }
                self.index_mut().tails[i] = n as u16;
                self.index_mut().count += 1;
            }
            return;
        }
        let fonts = self.storage.as_ptr().add(RECORD_BYTES).cast::<i32>();
        let font_index = match slice::from_raw_parts(fonts, self.index().descriptors)
            .iter()
            .position(|id| *id == font)
        {
            Some(i) => i,
            None if self.index().descriptors < FONT_SLOTS => {
                fonts.add(self.index().descriptors).write(font);
                self.index_mut().descriptors += 1;
                self.index().descriptors - 1
            }
            None => {
                self.reject_item();
                return;
            }
        };
        for strip in start / 80..(end + 79) / 80 {
            if self.index().count == CAPACITY {
                self.index_mut().capacity_exceeded = true;
                self.reject_item();
                return;
            }
            let i = strip as usize;
            let n = self.index().count as u16;
            entries.add(self.index().count).write(Entry {
                font: font_index as u8,
                cp: p.codepoint,
                x,
                y,
                next: NONE,
                style,
            });
            if self.index().tails[i] == NONE {
                self.index_mut().heads[i] = n
            } else {
                (*entries.add(self.index().tails[i] as usize)).next = n;
            }
            self.index_mut().tails[i] = n;
            self.index_mut().count += 1;
        }
    }
    fn use_packed(&mut self) -> bool {
        if !self.valid() {
            return false;
        }
        if matches!(self.index().records, Records::Packed | Records::Mixed) {
            return true;
        }
        if self.index().records == Records::Linked {
            self.index_mut().records = Records::NeedsPacked;
        }
        self.reject_item();
        false
    }

    // Keep the common six-byte position. A drop cap alone needs a scale prefix.
    #[inline(never)]
    pub(super) unsafe fn scaled(&mut self, paint: &GlyphPaint, glyph: *const c_void, scale: i32) {
        if !self.use_packed() {
            return;
        }
        if glyph.is_null() || !(1..=4096).contains(&scale) {
            self.reject_item();
            return;
        }
        let g = (*paint.source.font).decode(glyph);
        let Some(bits) = paint.source.resolve_record(glyph) else {
            self.reject_item();
            return;
        };
        let x = paint.x + i32::from(g.left) * scale / 256;
        let y = paint.y - i32::from(g.top) * scale / 256;
        let (Ok(left), Ok(top)) = (x.try_into(), y.try_into()) else {
            self.reject_item();
            return;
        };
        self.index_mut().body_bottom = self
            .body_bottom()
            .max(y + (i32::from(g.height) * scale + 255) / 256);
        let n = self.index().count;
        if (n + 2) * size_of::<Position>() + (self.index().descriptors + 1) * size_of::<Bitmap>()
            > RECORD_BYTES
        {
            self.index_mut().capacity_exceeded = true;
            self.reject_item();
            return;
        }
        self.storage
            .as_ptr()
            .cast::<Position>()
            .add(n)
            .write(Position {
                left: scale as i16,
                top: 0,
                glyph: SCALE,
            });
        self.index_mut().count += 1;
        self.add_packed(
            left,
            top,
            Bitmap {
                bits: bits.data,
                width: g.width,
                height: g.height,
                two_bit: (*paint.source.font).is2_bit,
                kind: PaintKind::Bitmap,
            },
        );
    }

    #[inline(never)]
    unsafe fn add_coverage(&mut self, paint: &GlyphPaint, p: textm::draw::Placement) {
        if !self.use_packed() {
            return;
        }
        let kind = match (p.scale_num, p.scale_den) {
            (1, 2) => PaintKind::Half,
            (3, 4) => PaintKind::SmallCaps,
            _ => {
                self.reject_item();
                return;
            }
        };
        let g = (*paint.source.font).decode(p.glyph);
        if g.width == 0 || g.height == 0 {
            return;
        }
        let Some(bits) = paint.source.resolve_record(p.glyph) else {
            self.reject_item();
            return;
        };
        let n = i32::from(p.scale_num);
        let d = i32::from(p.scale_den);
        let x = paint.x + p.x + i32::from(g.left) * n / d;
        let y = paint.y + p.y - i32::from(g.top) * n / d;
        let (Ok(left), Ok(top)) = (i16::try_from(x), i16::try_from(y)) else {
            self.reject_item();
            return;
        };
        self.index_mut().body_bottom = self
            .body_bottom()
            .max(y + (i32::from(g.height) * n + d - 1) / d);
        self.add_packed(
            left,
            top,
            Bitmap {
                bits: bits.data,
                width: g.width,
                height: g.height,
                two_bit: (*paint.source.font).is2_bit,
                kind,
            },
        );
    }

    #[inline(never)]
    pub(super) fn rect(
        &mut self,
        target: &xp_core::glyph::GlyphTarget,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        shade: bool,
    ) {
        if !self.use_packed() || w <= 0 || h <= 0 {
            return;
        }
        let (width, height) = if target.orientation & 1 == 0 {
            (target.height, target.width)
        } else {
            (target.width, target.height)
        };
        let left = x.max(0).max(target.clip.left);
        let top = y.max(0).max(target.clip.top);
        let right = x.saturating_add(w).min(width).min(target.clip.right);
        let bottom = y.saturating_add(h).min(height).min(target.clip.bottom);
        if right <= left || bottom <= top {
            return;
        }
        self.index_mut().body_bottom = self.body_bottom().max(bottom);
        let mut py = top;
        while py < bottom {
            let height = (bottom - py).min(255) as u8;
            let mut px = left;
            while px < right {
                let width = (right - px).min(255) as u8;
                unsafe {
                    self.add_packed(
                        px as i16,
                        py as i16,
                        Bitmap {
                            bits: ptr::null(),
                            width,
                            height,
                            two_bit: false,
                            kind: if shade {
                                PaintKind::Shade
                            } else {
                                PaintKind::Fill
                            },
                        },
                    );
                }
                if !self.valid() {
                    return;
                }
                px += i32::from(width);
            }
            py += i32::from(height);
        }
    }

    unsafe fn bitmap(&self, id: usize) -> *mut Bitmap {
        self.storage
            .as_ptr()
            .add(RECORD_BYTES)
            .cast::<Bitmap>()
            .sub(id + 1)
    }

    #[inline(never)]
    #[optimize(speed)]
    unsafe fn add_packed(&mut self, left: i16, top: i16, bitmap: Bitmap) {
        let count = self.index().count;
        let descriptors = self.index().descriptors;
        let positions = self.storage.as_ptr().cast::<Position>();
        let last = count
            .checked_sub(1)
            .map(|i| usize::from((*positions.add(i)).glyph));
        let id = last
            .filter(|&i| i < descriptors && *self.bitmap(i) == bitmap)
            .or_else(|| (0..descriptors).find(|&i| *self.bitmap(i) == bitmap))
            .unwrap_or(descriptors);
        let next = descriptors + usize::from(id == descriptors);
        if (count + 1) * core::mem::size_of::<Position>() + next * core::mem::size_of::<Bitmap>()
            > RECORD_BYTES
        {
            self.index_mut().capacity_exceeded = true;
            self.reject_item();
            return;
        }
        if id == descriptors {
            self.bitmap(id).write(bitmap);
            self.index_mut().descriptors = next;
        }
        positions.add(count).write(Position {
            left,
            top,
            glyph: id as u16,
        });
        self.index_mut().count += 1;
    }

    #[inline(never)]
    #[optimize(speed)]
    unsafe fn replay_packed(
        &self,
        t: &xp_core::glyph::GlyphTarget,
        surface: &mut Surface<'_>,
        positions: &[Position],
    ) {
        // Convert the strip once. Most placements fall outside it.
        let first = if t.orientation < 2 {
            t.height - t.origin_y - t.rows
        } else {
            t.origin_y
        };
        let last = first + t.rows;
        let horizontal = t.orientation & 1 == 0;
        let mut positions = positions.iter();
        while let Some(p) = positions.next() {
            if p.glyph == SCALE {
                if let Some(glyph) = positions.next() {
                    (*self.bitmap(usize::from(glyph.glyph))).draw(
                        surface,
                        glyph,
                        i32::from(p.left),
                    );
                }
                continue;
            }
            let start = i32::from(if horizontal { p.left } else { p.top });
            if start >= last {
                continue;
            }
            let bitmap = *self.bitmap(usize::from(p.glyph));
            let extent = if horizontal {
                bitmap.width
            } else {
                bitmap.height
            };
            if start + i32::from(extent) > first {
                bitmap.draw(surface, p, 0);
            }
        }
    }

    unsafe fn positions(&self) -> &[Position] {
        slice::from_raw_parts(self.storage.as_ptr().cast::<Position>(), self.index().count)
    }

    #[inline(never)]
    pub(crate) unsafe fn replay_images(
        &self,
        target: &direct::Target,
        count: usize,
        mut image: impl FnMut(usize),
    ) -> bool {
        let index = self.index();
        if !index.valid.get() || index.records != Records::Mixed {
            return false;
        }
        let t = &target.glyphs;
        let mut images = 0;
        for run in self.positions().split(|p| p.glyph == NONE) {
            if images != 0 {
                if images > count {
                    return false;
                }
                image(images - 1);
            }
            let bytes = slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize);
            let mut surface = Surface::from_validated(t, bytes);
            self.replay_packed(t, &mut surface, run);
            images += 1;
        }
        images == count + 1 || index.capacity_exceeded
    }

    #[inline(never)]
    pub(crate) unsafe fn replay(&mut self) -> bool {
        snapshot().is_some_and(|target| self.replay_to(&target))
    }

    #[optimize(speed)]
    pub(crate) unsafe fn replay_to(&mut self, target: &direct::Target) -> bool {
        if !self.index().valid.get() {
            return false;
        }
        let t = &target.glyphs;
        // Each linked list indexes an 80-row band. A transfer can request a slice within it.
        if t.buffer.is_null()
            || t.strip == 0
            || t.plane > 2
            || !(0..t.height).contains(&t.origin_y)
            || t.rows <= 0
            || t.rows > (t.height - t.origin_y).min(80 - t.origin_y % 80)
            || !(t.height == 528 || (cfg!(feature = "ssd1677-resident") && t.height == 480))
        {
            return false;
        }
        if (*(*target.fonts).registry.generation).load(Ordering::Relaxed) != self.index().captured {
            self.index().valid.set(false);
            return false;
        }
        let bytes = slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize);
        let mut surface = Surface::from_validated(t, bytes);
        if self.index().records == Records::Packed {
            self.replay_packed(t, &mut surface, self.positions());
            return true;
        }
        if self.index().records == Records::Linked {
            let mut index = self.index().heads[(t.origin_y / 80) as usize];
            while index != NONE && index != LAST {
                let g = *self
                    .storage
                    .as_ptr()
                    .cast::<FrozenGlyph>()
                    .add(usize::from(index));
                let two = g.link & TWO_BIT != 0;
                let len = (usize::from(g.width) * usize::from(g.height) * if two { 2 } else { 1 })
                    .div_ceil(8);
                surface.draw_placed_bitmap::<true>(
                    slice::from_raw_parts(g.bits, len),
                    g.left,
                    g.top,
                    g.width,
                    g.height,
                    two,
                );
                index = g.link & LAST;
            }
            return true;
        }
        let mut source: BitmapSource = core::mem::zeroed();
        let mut selected = None;
        let mut index = self.index().heads[(t.origin_y / 80) as usize];
        while index != NONE {
            let e = self
                .storage
                .as_ptr()
                .cast::<Entry>()
                .add(index as usize)
                .read();
            if selected != Some((e.font, e.style)) {
                let fonts = self.storage.as_ptr().add(RECORD_BYTES).cast::<i32>();
                let data = Owner::data(target.fonts, *fonts.add(usize::from(e.font)), e.style);
                if data.is_null() {
                    self.index().valid.set(false);
                    break;
                }
                font_registry::xp_font_registry_source(target.fonts, data, &mut source);
                selected = Some((e.font, e.style));
            }
            let data = &*source.font;
            let (_, g) = Font::new(data).glyph_with_pointer(e.cp);
            let Some(bits) = source.resolve_record(g) else {
                self.index().valid.set(false);
                break;
            };
            let d = Draw {
                glyph: data.decode(g),
                x: e.x.into(),
                y: e.y.into(),
                ascender: data.ascender,
                scale_num: 1,
                scale_den: 1,
                scale256: 256,
                kind: Kind::Normal as u8,
                two_bit: data.is2_bit.into(),
                state: 1,
                solid: 0,
            };
            surface.draw(slice::from_raw_parts(bits.data, bits.len as usize), &d);
            index = e.next;
        }
        if !self.index().valid.get() {
            bytes.fill(0);
        }
        self.index().valid.get()
    }
}

// A detached reader update can outlive its activity and the font cache's read lease.
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(crate) struct OwnedGlyphs {
    layout: GrayPlan,
    _bytes: Option<Buffer>,
}
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl OwnedGlyphs {
    /// With borrow set, paint and drop the result under the same font lease.
    pub(crate) unsafe fn prepare(
        resources: &'static abi::Resources,
        arena: &[u8],
        font: i32,
        left: i32,
        top: i32,
        owner: *const Owner,
        images: usize,
        borrow: bool,
    ) -> Option<Self> {
        let mut layout = GrayPlan::new(resources)?;
        layout.index_mut().records = if images == 0 {
            Records::Packed
        } else {
            Records::Mixed
        };
        prepare(&mut layout, arena, font, left, top);
        Self::detach(resources, layout, owner, images, borrow)
    }
    // Copy the recorded glyphs. Keep these values out of the recording's frames.
    #[inline(never)]
    unsafe fn detach(
        resources: &'static abi::Resources,
        layout: GrayPlan,
        owner: *const Owner,
        images: usize,
        borrow: bool,
    ) -> Option<Self> {
        if !layout.current(owner)
            || !layout.capacity_exceeded()
                && layout
                    .positions()
                    .iter()
                    .filter(|p| p.glyph == NONE)
                    .count()
                    != images
        {
            return None;
        }
        // The sleep raster consumes the plan before its caller releases the font lease.
        if borrow {
            return Some(Self {
                layout,
                _bytes: None,
            });
        }
        let byte_count = |b: Bitmap| {
            if matches!(b.kind, PaintKind::Fill | PaintKind::Shade) {
                return 0;
            }
            (usize::from(b.width) * usize::from(b.height) * if b.two_bit { 2 } else { 1 })
                .div_ceil(8)
        };
        let n = layout.index().descriptors;
        let total = (0..n).try_fold(0usize, |a, i| a.checked_add(byte_count(*layout.bitmap(i))))?;
        // The sealed plan grows positions from the front and descriptors from the back.
        // Copy detached pixels into the unused middle when the whole set fits.
        let start = core::mem::size_of_val(layout.positions());
        let end = RECORD_BYTES - n * core::mem::size_of::<Bitmap>();
        let (bytes, mut dst) = if total <= end - start {
            (None, layout.storage.as_ptr().add(start))
        } else {
            let bytes = Buffer::allocate(resources, abi::MEMORY_DEFAULT, total)?;
            let dst = bytes.as_ptr();
            (Some(bytes), dst)
        };
        for i in 0..n {
            let b = &mut *layout.bitmap(i);
            let len = byte_count(*b);
            if len != 0 {
                ptr::copy_nonoverlapping(b.bits, dst, len);
                b.bits = dst;
                dst = dst.add(len);
            }
        }
        Some(Self {
            layout,
            _bytes: bytes,
        })
    }
    pub(crate) unsafe fn paint_images(
        &self,
        target: &direct::Target,
        count: usize,
        image: impl FnMut(usize),
    ) -> bool {
        self.layout.replay_images(target, count, image)
    }
    pub(crate) fn bottom(&self) -> i32 {
        self.layout.body_bottom()
    }
    pub(crate) unsafe fn paint(&self, target: &xp_core::glyph::GlyphTarget) {
        let bytes = slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
        self.paint_into(target, bytes);
    }

    pub(crate) unsafe fn paint_into(&self, target: &xp_core::glyph::GlyphTarget, bytes: &mut [u8]) {
        let mut surface = Surface::from_validated(target, bytes);
        self.layout
            .replay_packed(target, &mut surface, self.layout.positions());
    }
}

pub(crate) unsafe fn snapshot() -> Option<direct::Target> {
    let mut out = core::mem::MaybeUninit::uninit();
    if direct::xp_native_render_target(out.as_mut_ptr()) == 0 {
        return None;
    }
    let t = out.assume_init();
    (t.glyphs.valid() && !t.fonts.is_null()).then_some(t)
}

// Recording may only borrow glyphs resident for the whole presentation.
struct Resident<'a> {
    provider: &'a Provider,
    missed: Cell<bool>,
}
// Shaping must select the same face as the scan. Glyph callbacks still use
// the resident wrapper so a missing bitmap cannot trigger I/O during replay.
#[cfg(feature = "complex-shaping")]
pub(crate) unsafe fn shaping_provider(provider: &Provider) -> &Provider {
    if core::ptr::fn_addr_eq(
        provider.family,
        family as unsafe extern "C" fn(*mut c_void, i32, *mut textm::native::Family),
    ) {
        (*provider.context.cast::<Resident>()).provider
    } else {
        provider
    }
}
unsafe extern "C" fn companion(ctx: *mut c_void, id: i32, _load: u8) -> i32 {
    let r = &*ctx.cast::<Resident>();
    r.provider
        .companion
        .map_or(0, |get| get(r.provider.context, id, 0))
}
unsafe extern "C" fn family(ctx: *mut c_void, id: i32, out: *mut textm::native::Family) {
    let r = &*ctx.cast::<Resident>();
    (r.provider.family)(r.provider.context, id, out)
}
unsafe fn miss(ctx: *mut c_void) {
    (*ctx.cast::<Resident>()).missed.set(true)
}
unsafe extern "C" fn glyph(ctx: *mut c_void, _: i32, _: u32, _: u8, _: *mut textm::Glyph) -> u8 {
    miss(ctx);
    0
}
unsafe extern "C" fn coverage(ctx: *mut c_void, _: i32, _: u32, _: u8) -> u8 {
    miss(ctx);
    0
}
unsafe extern "C" fn kern(ctx: *mut c_void, _: i32, _: u32, _: u32, _: u8) -> i8 {
    miss(ctx);
    0
}
unsafe extern "C" fn no_bidi_workspace() -> *mut xp_core::bidi::Workspace {
    ptr::null_mut()
}
unsafe extern "C" fn prewarm(ctx: *mut c_void, _: i32, _: *const u8, _: usize, _: u8) {
    miss(ctx)
}

#[inline(never)]
pub(crate) unsafe fn prepare(plan: &mut GrayPlan, arena: &[u8], font: i32, x: i32, y: i32) {
    let Some(target) = snapshot() else { return };
    let t = &target.glyphs;
    if t.strip != 0
        || !(t.height == 528 || (cfg!(feature = "ssd1677-resident") && t.height == 480))
        || !(t.width == 792 || (cfg!(feature = "ssd1677-resident") && t.width == 800))
        || t.scanning != 0
    {
        return;
    }
    let normal = font_registry::xp_font_registry_provider(target.fonts.cast());
    let resident = Resident {
        provider: &normal,
        missed: Cell::new(false),
    };
    let engine = textm::native::Engine::new(Provider {
        context: ptr::from_ref(&resident).cast_mut().cast(),
        family,
        glyph,
        coverage,
        kern,
        prewarm,
        bidi_acquire: if plan.buffered() {
            no_bidi_workspace
        } else {
            normal.bidi_acquire
        },
        diagnostic: None,
        companion: Some(companion),
        ..normal
    });
    plan.index_mut().captured = (*normal.generation).load(Ordering::Relaxed);
    plan.index().valid.set(true);
    let status = direct::record(
        arena,
        &target,
        &engine,
        super::Recording::Gray(plan),
        font,
        x,
        y,
    );
    if resident.missed.get() {
        plan.reject_item();
    }
    // Packed writes publish only complete entries. Never replay across a font change.
    let prefix = plan.capacity_exceeded()
        && matches!(plan.index().records, Records::Mixed | Records::Packed);
    plan.index().valid.set(
        (plan.valid() || prefix)
            && status == 0
            && plan.index().captured == (*normal.generation).load(Ordering::Relaxed),
    );
}
