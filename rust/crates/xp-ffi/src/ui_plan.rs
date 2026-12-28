//! Records and source views belong to one presentation. Replay never grows storage.
extern crate alloc;
use crate::app::stable_owner::allocate;
use crate::placement::{Bitmap, PaintKind};
use alloc::{
    alloc::{alloc, dealloc, Layout},
    boxed::Box,
};
use core::{
    mem::{align_of, size_of, MaybeUninit},
    ptr, slice,
};
use xp_core::{
    glyph::{Clip, Draw, GlyphTarget, Surface},
    strip::Strip,
};
use xp_ui::scene::{Command, Kind, Rect};

// xp-ui also exercises the arena without the firmware font owner.
#[cfg(not(test))]
#[path = "ui_plan/files.rs"]
pub(crate) mod files;
#[path = "ui_plan/signature.rs"]
mod signature;
#[cfg(any(test, all(feature = "display-uc8253", crust_shipping)))]
pub(crate) use signature::plan_columns;
#[cfg(test)]
pub use signature::xp_ui_plan_signature;
pub(crate) use signature::Signature;

const BUDGET: usize = 24 * 1024;
const PAGE: usize = 1024;
const END: u16 = u16::MAX;
#[repr(align(8))]
struct Slab([CellByte; PAGE]);
#[derive(Default)]
struct Tail {
    next: usize,
    limit: usize,
}
struct Arena {
    pages: [Option<Box<Slab>>; BUDGET / PAGE],
    count: u16,
    pending: u16,
}
impl Arena {
    #[optimize(speed)]
    fn put<T: Record>(&mut self, tail: &mut Tail, value: T, budget: usize) -> Option<u16> {
        const {
            assert!(align_of::<T>() <= align_of::<Slab>() && size_of::<T>() <= PAGE);
        }
        let mut at = tail.next.next_multiple_of(record_align::<T>());
        if at + record_size::<T>() > tail.limit {
            if size_of::<Plan>() + (usize::from(self.count) + 1) * (PAGE + 8) > budget {
                return None;
            }
            // Slab contains only MaybeUninit bytes, so no payload initialization is required.
            self.pages[usize::from(self.count)] = Some(unsafe {
                allocate(|p: *mut Slab| {
                    p.write(Slab([CellByte::uninit(); PAGE]));
                })?
            });
            at = usize::from(self.count) * PAGE;
            self.count += 1;
            tail.limit = usize::from(self.count) * PAGE;
        }
        tail.next = at + record_size::<T>();
        let page = self.pages[at / PAGE].as_mut()?;
        unsafe {
            page.0.as_mut_ptr().add(at % PAGE).cast::<T>().write(value);
        }
        Some(at as u16)
    }
    // Offsets refer to the last type written. Pending and Descriptor share
    // one slot. No page can move or be freed during replay.
    #[optimize(speed)]
    unsafe fn get<T: Copy>(&self, offset: u16) -> T {
        let at = usize::from(offset);
        self.pages
            .get_unchecked(at / PAGE)
            .as_ref()
            .unwrap_unchecked()
            .0
            .as_ptr()
            .add(at % PAGE)
            .cast::<T>()
            .read()
    }
    #[optimize(speed)]
    unsafe fn change<T: Copy>(&mut self, offset: u16, value: T) {
        let at = usize::from(offset);
        self.pages[at / PAGE]
            .as_mut()
            .unwrap_unchecked()
            .0
            .as_mut_ptr()
            .add(at % PAGE)
            .cast::<T>()
            .write(value)
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
struct Header {
    native: Rect,
    next: u16,
    payload: u16,
    clip: u16,
    kind: u8,
    style: u8,
}
const _: () = assert!(size_of::<Header>() == 16);
#[derive(Copy, Clone)]
struct StoredClip {
    rect: Rect,
    previous: u16,
}
impl Header {
    fn paint(self) -> u8 {
        self.style >> 2
    }
    fn orientation(self) -> u8 {
        self.style & 3
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
struct Shape {
    rect: Rect,
    radius: u8,
    width: u8,
    corners: u8,
    reserved: u8,
}
const _: () = assert!(size_of::<Shape>() == 12);

const TEXT: u8 = 16;
#[repr(C)]
#[derive(Clone, Copy)]
struct Descriptor {
    bitmap: Bitmap,
    previous: u16,
}
// This slot becomes a Descriptor after the Files pixel batch is resident.
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg_attr(target_pointer_width = "64", repr(align(8)))]
struct Pending {
    id: i32,
    cp: u32,
    style: u8,
    kind: PaintKind,
    previous: u16,
    #[cfg(target_pointer_width = "64")]
    padding: [u32; 3],
}
const _: () = assert!(
    size_of::<Pending>() == size_of::<Descriptor>()
        && align_of::<Pending>() == align_of::<Descriptor>()
);
#[derive(Clone, Copy)]
struct Run {
    positions: u16,
    count: u16,
    left: i16,
    top: i16,
    descriptor_page: u16,
}

// Descriptors are at least four-byte aligned, so a byte indexes one within its slab.
#[repr(C)]
#[derive(Clone, Copy)]
struct RunPosition {
    dx: i8,
    dy: i8,
    descriptor_word: u8,
}
const _: () = assert!(align_of::<Descriptor>() >= 4 && size_of::<RunPosition>() == 3);

pub struct Plan {
    positions: Tail,
    image_owner: u16,
    layer_owner: u16,
    borrowed_glyphs: u16,
    copied_glyphs: u16,
    owned_overhead: usize,
    arena: Arena,
    records: Tail,
    first: u16,
    last: u16,
    last_clip: u16,
    width: i32,
    height: i32,
    budget: usize,
    failed: bool,
}

#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Plan>() == 148);

#[optimize(speed)]
fn clipped(r: Clip, viewport: Rect) -> Option<Rect> {
    let x = r.left.max(i32::from(viewport.x));
    let y = r.top.max(i32::from(viewport.y));
    let right = r.right.min(i32::from(viewport.x) + i32::from(viewport.w));
    let bottom = r.bottom.min(i32::from(viewport.y) + i32::from(viewport.h));
    (x < right && y < bottom).then(|| Rect {
        x: x as i16,
        y: y as i16,
        w: (right - x) as i16,
        h: (bottom - y) as i16,
    })
}
#[optimize(speed)]
fn as_clip(r: Rect) -> Clip {
    Clip {
        left: i32::from(r.x),
        top: i32::from(r.y),
        right: i32::from(r.x) + i32::from(r.w),
        bottom: i32::from(r.y) + i32::from(r.h),
    }
}
impl Plan {
    // Widget callbacks can check for recording errors while Files still owns
    // unbound descriptors. Only a fully bound plan may read bitmap payloads.
    fn replayable(&self) -> bool {
        !self.failed && self.arena.pending == END
    }
    fn reserve_resource_header(&mut self) -> bool {
        if size_of::<Plan>() + usize::from(self.arena.count) * (PAGE + 8) + 8 > self.budget {
            return false;
        }
        self.budget -= 8;
        self.owned_overhead += 8;
        true
    }
    #[optimize(speed)]
    fn clip_index(&mut self, rect: Rect) -> Option<u16> {
        let mut id = self.last_clip;
        while id != END {
            let clip = unsafe { self.arena.get::<StoredClip>(id) };
            if clip.rect == rect {
                return Some(id);
            }
            id = clip.previous;
        }
        self.last_clip = self.arena.put(
            &mut self.records,
            StoredClip {
                rect,
                previous: self.last_clip,
            },
            self.budget,
        )?;
        Some(self.last_clip)
    }
    #[optimize(speed)]
    fn append(&mut self, header: Header) -> Option<()> {
        let at = self.arena.put(&mut self.records, header, self.budget)?;
        if self.last == END {
            self.first = at;
        } else {
            let mut prev = unsafe { self.arena.get::<Header>(self.last) };
            prev.next = at;
            unsafe {
                self.arena.change(self.last, prev);
            }
        }
        self.last = at;
        Some(())
    }
    pub(crate) fn native(&self, r: Rect, orientation: u8) -> Rect {
        let c = as_clip(r);
        match orientation {
            0 => Rect {
                x: r.y,
                y: (self.height - c.right) as i16,
                w: r.h,
                h: r.w,
            },
            1 => Rect {
                x: (self.width - c.right) as i16,
                y: (self.height - c.bottom) as i16,
                ..r
            },
            2 => Rect {
                x: (self.width - c.bottom) as i16,
                y: r.x,
                w: r.h,
                h: r.w,
            },
            _ => r,
        }
    }
    #[optimize(speed)]
    fn shape(&mut self, cmd: &Command, clip: Clip, orientation: u8) -> Option<()> {
        if orientation > 3 || cmd.paint > 3 || cmd.corners > 16 {
            return None;
        }
        let Some(clip) = clipped(clip, viewport(self, orientation)) else {
            return Some(());
        };
        let mut ink = as_clip(cmd.rect);
        match Kind::from_byte(cmd.kind)? {
            Kind::Line => {
                let (x, y) = (ink.left, ink.top);
                ink.left = x.min(ink.right);
                ink.top = y.min(ink.bottom);
                ink.right = x.max(ink.right) + 1;
                ink.bottom = y.max(ink.bottom) + i32::from(cmd.width.max(1));
            }
            Kind::Triangle => {
                ink.bottom += 1;
                ink.right += 1;
            }
            Kind::Stroke
                if cmd.radius == 0
                    && i32::from(cmd.width) * 2 > i32::from(cmd.rect.w.min(cmd.rect.h)) =>
            {
                // Crossed legacy insets can extend outside the original rectangle.
                let width = i32::from(cmd.width);
                let original = ink;
                ink.left = original.left.min(original.right - width);
                ink.right = original.right.max(original.left + width);
                ink.top = original.top.min(original.bottom - width);
                ink.bottom = original.bottom.max(original.top + width);
            }
            Kind::Fill
                if cmd.corners != 0 && cmd.corners != 15 && i16::from(cmd.radius) >= cmd.rect.w =>
            {
                // The native partial-corner side blocks include both radius endpoints.
                ink.left -= 1;
                ink.right += 1;
            }
            Kind::Fill | Kind::Stroke | Kind::InkShade => {}
            _ => return None,
        }
        let Some(ink) = clipped(ink, clip) else {
            return Some(());
        };
        let payload = self.arena.put(
            &mut self.records,
            Shape {
                rect: cmd.rect,
                radius: cmd.radius,
                width: cmd.width,
                corners: cmd.corners,
                reserved: 0,
            },
            self.budget,
        )?;
        let clip = self.clip_index(clip)?;
        self.append(Header {
            native: self.native(ink, orientation),
            next: END,
            payload,
            kind: cmd.kind,
            style: (cmd.paint << 2) | orientation,
            clip,
        })
    }
}
fn extent(bitmap: Bitmap) -> usize {
    (usize::from(bitmap.width) * usize::from(bitmap.height) * if bitmap.two_bit { 2 } else { 1 })
        .div_ceil(8)
}

impl Drop for Plan {
    fn drop(&mut self) {
        let mut layer = self.layer_owner;
        while layer != END {
            unsafe {
                let r = self.arena.get::<Layer>(layer);
                (r.release)(r.owner);
                layer = r.previous;
            }
        }
        let mut image = self.image_owner;
        while image != END {
            unsafe {
                let r = self.arena.get::<ImageRecord>(image);
                if r.owned {
                    let n = usize::from(r.image.width).div_ceil(8) * usize::from(r.image.height);
                    dealloc(r.image.bits.cast_mut(), Layout::array::<u8>(n).unwrap());
                }
                image = r.previous;
            }
        }
        let mut id = self.copied_glyphs;
        while id != END {
            unsafe {
                let d = self.arena.get::<Descriptor>(id);
                dealloc(
                    d.bitmap.bits.cast_mut(),
                    Layout::array::<u8>(extent(d.bitmap)).unwrap(),
                );
                id = d.previous;
            }
        }
    }
}
impl Plan {
    #[optimize(speed)]
    unsafe fn descriptor(&mut self, bitmap: Bitmap, borrow: bool) -> Option<u16> {
        let n = extent(bitmap);
        // A preview can mix copied page glyphs and flash labels. Search only compatible storage.
        let previous = if borrow {
            self.borrowed_glyphs
        } else {
            self.copied_glyphs
        };
        let mut id = previous;
        if borrow {
            // Flash glyphs can be matched by address before reading their metrics.
            while id != END {
                let d = self.arena.get::<Descriptor>(id);
                if d.bitmap.bits == bitmap.bits && d.bitmap == bitmap {
                    return Some(id);
                }
                id = d.previous;
            }
        } else {
            while id != END {
                let d = self.arena.get::<Descriptor>(id);
                if (Bitmap {
                    bits: bitmap.bits,
                    ..d.bitmap
                }) == bitmap
                    && slice::from_raw_parts(d.bitmap.bits, n)
                        == slice::from_raw_parts(bitmap.bits, n)
                {
                    return Some(id);
                }
                id = d.previous;
            }
        }

        let id = self.arena.put(
            &mut self.records,
            Descriptor { bitmap, previous },
            self.budget,
        )?;
        if !borrow {
            if !self.reserve_resource_header() {
                return None;
            }
            self.copy_bitmap(id, bitmap)?;
        } else {
            self.borrowed_glyphs = id;
        }
        Some(id)
    }
    unsafe fn copy_bitmap(&mut self, id: u16, mut bitmap: Bitmap) -> Option<()> {
        let previous = self.copied_glyphs;
        let n = extent(bitmap);
        let copy = alloc(Layout::array::<u8>(n).ok()?);
        if copy.is_null() {
            return None;
        }
        ptr::copy_nonoverlapping(bitmap.bits, copy, n);
        bitmap.bits = copy;
        self.arena.change(id, Descriptor { bitmap, previous });
        self.copied_glyphs = id;
        Some(())
    }
    #[optimize(speed)]
    unsafe fn pending_descriptor(
        &mut self,
        id: i32,
        style: u8,
        cp: u32,
        kind: PaintKind,
    ) -> Option<u16> {
        let mut index = self.arena.pending;
        while index != END {
            let d = self.arena.get::<Pending>(index);
            if (d.id, d.style, d.cp, d.kind) == (id, style, cp, kind) {
                return Some(index);
            }
            index = d.previous;
        }
        if !self.reserve_resource_header() {
            return None;
        }
        self.arena.pending = self.arena.put(
            &mut self.records,
            Pending {
                id,
                style,
                cp,
                kind,
                previous: self.arena.pending,
                #[cfg(target_pointer_width = "64")]
                padding: [0; 3],
            },
            self.budget,
        )?;
        Some(self.arena.pending)
    }
    pub(crate) unsafe fn glyph(
        &mut self,
        d: &Draw,
        bits: &[u8],
        borrow: bool,
        target: &GlyphTarget,
    ) -> Option<()> {
        self.place(d, bits, borrow, target, None)
    }
    #[optimize(speed)]
    pub(crate) unsafe fn place(
        &mut self,
        d: &Draw,
        bits: &[u8],
        borrow: bool,
        target: &GlyphTarget,
        key: Option<(i32, u8, u32)>,
    ) -> Option<()> {
        let g = d.glyph;
        let (n, den) = if d.kind == 2 {
            (d.scale_num, d.scale_den)
        } else {
            (1, 1)
        };
        if n <= 0 || den <= 0 {
            return None;
        }
        let rotated = d.kind == 1;
        let x = d.x
            + if rotated {
                d.ascender - i32::from(g.top)
            } else {
                i32::from(g.left) * n / den
            };
        let y = d.y
            - if rotated {
                i32::from(g.left)
            } else {
                i32::from(g.top) * n / den
            };
        let w = (i32::from(g.width) * n + den - 1) / den;
        let h = (i32::from(g.height) * n + den - 1) / den;
        if w == 0 || h == 0 {
            return Some(());
        }
        let bounds = if rotated {
            Clip {
                left: x,
                top: y - w + 1,
                right: x + h,
                bottom: y + 1,
            }
        } else {
            Clip {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            }
        };
        let Some(clip) = clipped(target.clip, viewport(self, target.orientation)) else {
            return Some(());
        };
        let Some(ink) = clipped(bounds, clip) else {
            return Some(());
        };
        if d.solid != 0 {
            return self.shape(
                &Command {
                    rect: ink,
                    kind: Kind::Fill as u8,
                    paint: u8::from(d.state == 0),
                    ..Command::default()
                },
                target.clip,
                target.orientation,
            );
        }
        let kind = if n == den {
            PaintKind::Bitmap
        } else if n * 2 == den {
            PaintKind::Half
        } else if n * 4 == den * 3 {
            PaintKind::SmallCaps
        } else {
            return None;
        };
        let bitmap = Bitmap {
            bits: bits.as_ptr(),
            width: g.width,
            height: g.height,
            two_bit: d.two_bit != 0,
            kind,
        };
        let glyph = if let Some((id, style, cp)) = key {
            self.pending_descriptor(id, style, cp, kind)?
        } else {
            if bits.len() < extent(bitmap) {
                return None;
            }
            self.descriptor(bitmap, borrow)?
        };
        let left = i16::try_from(x).ok()?;
        let top = i16::try_from(y).ok()?;
        let native = self.native(ink, target.orientation);
        let clip = self.clip_index(clip)?;
        let paint = d.state | (u8::from(rotated) << 1);
        let descriptor_page = glyph & !(PAGE as u16 - 1);
        let mut pos = RunPosition {
            dx: 0,
            dy: 0,
            descriptor_word: ((glyph - descriptor_page) / 4) as u8,
        };
        if self.last != END {
            let mut head = self.arena.get::<Header>(self.last);
            if head.kind == TEXT
                && head.clip == clip
                && head.orientation() == target.orientation
                && head.paint() == paint
            {
                let mut run = self.arena.get::<Run>(head.payload);
                let dx = i8::try_from(x - i32::from(run.left));
                let dy = i8::try_from(y - i32::from(run.top));
                let next =
                    usize::from(run.positions) + usize::from(run.count) * size_of::<RunPosition>();
                if let (Ok(dx), Ok(dy)) = (dx, dy) {
                    if run.count < 32
                        && run.descriptor_page == descriptor_page
                        && next == self.positions.next
                        && next + size_of::<RunPosition>() <= self.positions.limit
                    {
                        pos.dx = dx;
                        pos.dy = dy;
                        self.arena.put(&mut self.positions, pos, self.budget)?;
                        run.count += 1;
                        self.arena.change(head.payload, run);
                        let a = as_clip(head.native);
                        let b = as_clip(native);
                        let x = a.left.min(b.left);
                        let y = a.top.min(b.top);
                        head.native = Rect {
                            x: x as i16,
                            y: y as i16,
                            w: (a.right.max(b.right) - x) as i16,
                            h: (a.bottom.max(b.bottom) - y) as i16,
                        };
                        self.arena.change(self.last, head);
                        return Some(());
                    }
                }
            }
        }
        let positions = self.arena.put(&mut self.positions, pos, self.budget)?;
        let payload = self.arena.put(
            &mut self.records,
            Run {
                positions,
                count: 1,
                left,
                top,
                descriptor_page,
            },
            self.budget,
        )?;
        self.append(Header {
            native,
            next: END,
            payload,
            kind: TEXT,
            style: (paint << 2) | target.orientation,
            clip,
        })
    }
    #[optimize(speed)]
    unsafe fn draw_run(&self, h: Header, t: &GlyphTarget, bytes: &mut [u8]) {
        let run = self.arena.get::<Run>(h.payload);
        let mut surface = Surface::from_validated(t, bytes);
        let rotated = h.paint() & 2 != 0;
        let black = h.paint() & 1 != 0;
        // In portrait each band is a vertical slice of the text run.
        let portrait = t.orientation == 0 && !rotated && t.strip != 0;
        let right = t.height - t.origin_y;
        for i in 0..run.count {
            let pos = self
                .arena
                .get::<RunPosition>(run.positions + i * size_of::<RunPosition>() as u16);
            let glyph = run.descriptor_page + u16::from(pos.descriptor_word) * 4;
            let d = self.arena.get::<Descriptor>(glyph).bitmap;
            let left = run.left + i16::from(pos.dx);
            let top = run.top + i16::from(pos.dy);
            let (x, y, w, height) = (
                i32::from(left),
                i32::from(top),
                i32::from(d.width),
                i32::from(d.height),
            );
            let intersects = if portrait {
                x < right && x + w > right - t.rows
            } else if rotated {
                t.intersects_strip(x, y - w + 1, x + height - 1, y)
            } else {
                t.intersects_strip(x, y, x + w - 1, y + height - 1)
            };
            if !intersects {
                continue;
            }
            let bits = slice::from_raw_parts(d.bits, extent(d));
            if d.kind == PaintKind::Bitmap {
                surface.placed_ink(
                    bits, left, top, d.width, d.height, d.two_bit, black, rotated,
                );
            } else {
                let (n, den) = if d.kind == PaintKind::Half {
                    (1, 2)
                } else {
                    (3, 4)
                };
                let glyph = xp_core::font::raw::Glyph {
                    width: d.width,
                    height: d.height,
                    left: 0,
                    top: 0,
                    advance_x: 0,
                    data_offset: 0,
                    data_length: bits.len() as u16,
                };
                surface.draw(
                    bits,
                    &Draw {
                        glyph,
                        x,
                        y,
                        ascender: 0,
                        scale_num: n,
                        scale_den: den,
                        scale256: 256,
                        kind: 2,
                        two_bit: u8::from(d.two_bit),
                        state: u8::from(black),
                        solid: 0,
                    },
                );
            }
        }
    }
    pub(crate) fn refuse(&mut self) {
        self.failed = true;
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_create(width: u16, height: u16, budget: usize) -> *mut Plan {
    if width == 0
        || height == 0
        || width > i16::MAX as u16
        || height > i16::MAX as u16
        || budget < size_of::<Plan>() + 8
    {
        return ptr::null_mut();
    }
    allocate(|p: *mut Plan| {
        ptr::addr_of_mut!((*p).arena.pages).write(core::array::from_fn(|_| None));
        ptr::addr_of_mut!((*p).arena.count).write(0);
        ptr::addr_of_mut!((*p).records).write(Tail::default());
        ptr::addr_of_mut!((*p).arena.pending).write(END);
        ptr::addr_of_mut!((*p).last_clip).write(END);
        ptr::addr_of_mut!((*p).first).write(END);
        ptr::addr_of_mut!((*p).positions).write(Tail::default());
        ptr::addr_of_mut!((*p).copied_glyphs).write(END);
        ptr::addr_of_mut!((*p).borrowed_glyphs).write(END);
        ptr::addr_of_mut!((*p).image_owner).write(END);
        ptr::addr_of_mut!((*p).layer_owner).write(END);
        ptr::addr_of_mut!((*p).owned_overhead).write(0);
        ptr::addr_of_mut!((*p).last).write(END);
        ptr::addr_of_mut!((*p).width).write(i32::from(width));
        ptr::addr_of_mut!((*p).height).write(i32::from(height));
        ptr::addr_of_mut!((*p).budget).write(budget.min(BUDGET) - 8);
        ptr::addr_of_mut!((*p).failed).write(false);
    })
    .map_or(ptr::null_mut(), Box::into_raw)
}
#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_drop(plan: *mut Plan) {
    if !plan.is_null() {
        drop(Box::from_raw(plan))
    }
}
#[no_mangle]
pub extern "C" fn xp_ui_plan_clear(plan: &mut Plan, byte: u8) {
    if !plan.failed {
        plan.failed = plan.clear(byte).is_none();
    }
}
#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_shape(
    plan: &mut Plan,
    cmd: &Command,
    clip: Clip,
    orientation: u8,
) -> bool {
    if !plan.failed {
        plan.failed = plan.shape(cmd, clip, orientation).is_none();
    }
    !plan.failed
}
#[no_mangle]
pub extern "C" fn xp_ui_plan_ready(plan: &Plan) -> bool {
    !plan.failed
}
#[no_mangle]
pub extern "C" fn xp_ui_plan_text_cursor(plan: &Plan) -> u32 {
    // A run can extend in place. Its positions and the last operation both fit in the plan budget.
    (u32::from(plan.last) << 16) | plan.positions.next as u32
}
#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_bytes(plan: &Plan) -> usize {
    size_of::<Plan>() + 8 + plan.owned_overhead + usize::from(plan.arena.count) * (PAGE + 8)
}
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_ui_plan_replay(plan: &Plan, band: &GlyphTarget) -> bool {
    if !plan.replayable()
        || band.buffer.is_null()
        || !band.valid()
        || band.width != plan.width
        || band.height != plan.height
    {
        return false;
    }
    let bytes = slice::from_raw_parts_mut(band.buffer, band.buffer_len as usize);
    let mut t = ptr::read(band);
    let mut cursor = plan.first;
    while cursor != END {
        let h = plan.arena.get::<Header>(cursor);
        cursor = h.next;
        if h.kind == GROUP {
            let group = plan.arena.get::<Group>(h.payload);
            if group.selected.read() != group.value {
                cursor = plan.arena.get::<Header>(group.last).next;
            }
            continue;
        }
        let top = i32::from(h.native.y);
        if h.native.h == 0
            || top >= band.origin_y + band.rows
            || top + i32::from(h.native.h) <= band.origin_y
        {
            continue;
        }
        if h.kind == CLEAR {
            bytes[..(band.rows * band.stride) as usize].fill(h.payload as u8);
            continue;
        }
        t.orientation = h.orientation();
        t.clip = as_clip(plan.arena.get::<StoredClip>(h.clip).rect);
        if h.kind == LAYER {
            let layer = plan.arena.get::<Layer>(h.payload);
            (layer.paint)(layer.owner, &t, bytes);
            continue;
        }
        if h.kind == IMAGE {
            draw_image(plan.arena.get::<ImageRecord>(h.payload).image, &t, bytes);
            continue;
        }
        if h.kind == POLYGON {
            draw_triangle(plan.arena.get(h.payload), h.paint(), &t, bytes);
            continue;
        }
        if h.kind == TEXT {
            plan.draw_run(h, &t, bytes);
            continue;
        }
        let shape = plan.arena.get::<Shape>(h.payload);
        let cmd = Command {
            kind: h.kind,
            paint: h.paint(),
            rect: shape.rect,
            radius: shape.radius,
            width: shape.width,
            corners: shape.corners,
            ..Command::default()
        };
        let Some(mut strip) = Strip::new(ptr::read(&t), bytes) else {
            return false;
        };
        xp_ui::draw::replay_geometry(&mut strip, &cmd);
    }
    true
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Image {
    pub(crate) bits: *const u8,
    pub(crate) rect: Rect,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) mode: u8,
    pub(crate) rotation: u8,
    pub(crate) flags: u8,
}
#[derive(Clone, Copy)]
struct ImageRecord {
    image: Image,
    previous: u16,
    owned: bool,
}
#[derive(PartialEq, Eq)]
enum ImageStorage {
    Borrow,
    Copy,
    Stage,
}
const IMAGE: u8 = 17;
const POLYGON: u8 = 18;
const CLEAR: u8 = 19;
const GROUP: u8 = 20;
const LAYER: u8 = 21;

#[derive(Clone, Copy)]
struct Group {
    last: u16,
    selected: *const u32,
    value: u32,
}

#[derive(Clone, Copy)]
struct Layer {
    owner: *mut (),
    paint: unsafe fn(*mut (), &GlyphTarget, &mut [u8]),
    signature: unsafe fn(*const (), &mut Signature),
    release: unsafe fn(*mut ()),
    previous: u16,
}

impl Plan {
    pub(crate) fn last_header(&self) -> u16 {
        self.last
    }

    pub(crate) unsafe fn move_to_end(&mut self, index: u16) -> Option<()> {
        if self.last == index {
            return Some(());
        }
        let mut header = self.arena.get::<Header>(index);
        let mut sentinel = header;
        sentinel.native = Rect::default();
        sentinel.kind = CLEAR;
        self.arena.change(index, sentinel);
        header.next = END;
        self.append(header)
    }

    pub(crate) unsafe fn has_group(&self, selected: *const u32, value: u32) -> bool {
        let mut cursor = self.first;
        while cursor != END {
            let h = self.arena.get::<Header>(cursor);
            if h.kind == GROUP {
                let group = self.arena.get::<Group>(h.payload);
                if group.selected == selected && group.value == value {
                    return true;
                }
            }
            cursor = h.next;
        }
        false
    }
    pub(crate) fn begin_group(&mut self, selected: *const u32, value: u32) -> Option<u16> {
        let payload = self.arena.put(
            &mut self.records,
            Group {
                last: END,
                selected,
                value,
            },
            self.budget,
        )?;
        self.append(Header {
            native: Rect::default(),
            next: END,
            payload,
            clip: END,
            kind: GROUP,
            style: 0,
        })?;
        Some(self.last)
    }

    pub(crate) unsafe fn end_group(&mut self, start: u16) -> Option<u16> {
        // The zero-area terminator also keeps later text out of the last grouped run.
        self.append(Header {
            native: Rect::default(),
            next: END,
            payload: 0,
            clip: END,
            kind: CLEAR,
            style: 0,
        })?;
        let payload = self.arena.get::<Header>(start).payload;
        let mut group = self.arena.get::<Group>(payload);
        group.last = self.last;
        self.arena.change(payload, group);
        Some(payload)
    }

    pub(crate) fn charge(&mut self, bytes: usize) -> Option<()> {
        let available = self
            .budget
            .checked_sub(size_of::<Plan>() + usize::from(self.arena.count) * (PAGE + 8))?;
        if bytes > available {
            return None;
        }
        self.budget -= bytes;
        self.owned_overhead += bytes;
        Some(())
    }

    pub(crate) unsafe fn layer<T>(
        &mut self,
        owner: Box<T>,
        other_bytes: usize,
        bounds: Rect,
        clip: Clip,
        orientation: u8,
        paint: unsafe fn(*mut (), &GlyphTarget, &mut [u8]),
        signature: unsafe fn(*const (), &mut Signature),
    ) -> Option<*mut T> {
        let mut h = self.header(as_clip(bounds), clip, orientation, LAYER, 0)??;
        self.charge(size_of::<T>().checked_add(8)?.checked_add(other_bytes)?)?;
        let mut entry = Layer {
            owner: ptr::null_mut(),
            paint,
            signature,
            release: |p| drop(Box::from_raw(p.cast::<T>())),
            previous: self.layer_owner,
        };
        let payload = self.arena.put(&mut self.records, entry, self.budget)?;
        h.payload = payload;
        self.append(h)?;
        let raw = Box::into_raw(owner);
        entry.owner = raw.cast();
        self.arena.change(payload, entry);
        self.layer_owner = payload;
        Some(raw)
    }
}
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Triangle {
    pub(crate) coordinates: [i16; 6],
}

// Keep viewport setup off the scene recorder frame while replay calls the SDK.
#[inline(never)]
fn viewport(plan: &Plan, orientation: u8) -> Rect {
    let (w, h) = if orientation & 1 == 0 {
        (plan.height, plan.width)
    } else {
        (plan.width, plan.height)
    };
    Rect {
        x: 0,
        y: 0,
        w: w as i16,
        h: h as i16,
    }
}
impl Plan {
    fn clear(&mut self, byte: u8) -> Option<()> {
        self.append(Header {
            native: viewport(self, 3),
            next: END,
            payload: u16::from(byte),
            clip: END,
            kind: CLEAR,
            style: 3,
        })
    }

    fn header(
        &mut self,
        bounds: Clip,
        clip: Clip,
        orientation: u8,
        kind: u8,
        paint: u8,
    ) -> Option<Option<Header>> {
        if orientation > 3 {
            return None;
        }
        let Some(clip) = clipped(clip, viewport(self, orientation)) else {
            return Some(None);
        };
        let Some(ink) = clipped(bounds, clip) else {
            return Some(None);
        };
        Some(Some(Header {
            native: self.native(ink, orientation),
            next: END,
            payload: END,
            kind,
            style: (paint << 2) | orientation,
            clip: self.clip_index(clip)?,
        }))
    }
    unsafe fn image(
        &mut self,
        mut image: Image,
        clip: Clip,
        orientation: u8,
        storage: ImageStorage,
    ) -> Option<*mut u8> {
        let Some(mut h) = self.header(as_clip(image.rect), clip, orientation, IMAGE, 0)? else {
            return Some(ptr::null_mut());
        };
        let packed = image.flags & 8 != 0;
        if packed && storage != ImageStorage::Copy {
            return None;
        }
        image.flags &= !8;
        if (image.bits.is_null() && storage != ImageStorage::Stage)
            || image.width == 0
            || image.height == 0
            || image.flags & !7 != 0
            || image.mode > 6
            || image.rotation > 3
        {
            return None;
        }
        let n = usize::from(image.width).div_ceil(8) * usize::from(image.height);
        let id = self.arena.put(
            &mut self.records,
            ImageRecord {
                image,
                previous: self.image_owner,
                owned: false,
            },
            self.budget,
        )?;
        if storage != ImageStorage::Borrow {
            if n >= (self.width as usize).div_ceil(8) * self.height as usize
                || !self.reserve_resource_header()
            {
                return None;
            }
            let copy = alloc(Layout::array::<u8>(n).ok()?);
            if copy.is_null() {
                return None;
            }
            if storage == ImageStorage::Stage {
                ptr::write_bytes(copy, 0, n);
            } else if packed {
                ptr::write_bytes(copy, 0, n);
                let width = usize::from(image.width);
                for y in 0..usize::from(image.height) {
                    for x in 0..width {
                        let bit = y * width + x;
                        if *image.bits.add(bit / 8) & (0x80 >> (bit % 8)) != 0 {
                            *copy.add(y * width.div_ceil(8) + x / 8) |= 0x80 >> (x % 8);
                        }
                    }
                }
            } else {
                ptr::copy_nonoverlapping(image.bits, copy, n);
            }
            image.bits = copy;

            self.arena.change(
                id,
                ImageRecord {
                    image,
                    previous: self.image_owner,
                    owned: true,
                },
            );
            self.image_owner = id;
        }
        h.payload = id;
        self.append(h)?;
        Some(image.bits.cast_mut())
    }
    fn triangle(&mut self, tri: Triangle, clip: Clip, orientation: u8, paint: u8) -> Option<()> {
        if paint > 1 {
            return None;
        }
        let [ax, ay, bx, by, cx, cy] = tri.coordinates;
        let b = Clip {
            left: i32::from(ax.min(bx).min(cx)),
            right: i32::from(ax.max(bx).max(cx)) + 1,
            top: i32::from(ay.min(by).min(cy)) + 1,
            bottom: i32::from(ay.max(by).max(cy)) + 1,
        };
        let Some(mut h) = self.header(b, clip, orientation, POLYGON, paint)? else {
            return Some(());
        };
        h.payload = self.arena.put(&mut self.records, tri, self.budget)?;
        self.append(h)
    }
}
fn visible(t: &GlyphTarget) -> Option<Rect> {
    let r = match t.orientation {
        0 => Rect {
            x: (t.height - t.origin_y - t.rows) as i16,
            y: 0,
            w: t.rows as i16,
            h: t.width as i16,
        },
        1 => Rect {
            x: 0,
            y: (t.height - t.origin_y - t.rows) as i16,
            w: t.width as i16,
            h: t.rows as i16,
        },
        2 => Rect {
            x: t.origin_y as i16,
            y: 0,
            w: t.rows as i16,
            h: t.width as i16,
        },
        _ => Rect {
            x: 0,
            y: t.origin_y as i16,
            w: t.width as i16,
            h: t.rows as i16,
        },
    };
    clipped(t.clip, r)
}
/// Nearest-neighbor sampling from a clipped destination offset.
#[derive(Clone, Copy)]
struct ImageAxis {
    index: u32,
    extent: u32,
    whole: u32,
    remainder: u32,
    fraction: u32,
    denominator: u32,
}

impl ImageAxis {
    fn new(offset: i32, source: i32, destination: i32, tiled: bool) -> Self {
        let extent = source as u32;
        let offset = offset as u32;
        if tiled || source == destination {
            return Self {
                index: if tiled { offset % extent } else { offset },
                extent,
                whole: 1,
                remainder: 0,
                fraction: 0,
                denominator: 1,
            };
        }
        let denominator = destination as u32;
        let initial = u64::from(offset) * u64::from(extent);
        Self {
            index: (initial / u64::from(denominator)) as u32,
            extent,
            whole: extent / denominator,
            remainder: extent % denominator,
            fraction: (initial % u64::from(denominator)) as u32,
            denominator,
        }
    }

    fn take(&mut self) -> i32 {
        let current = self.index;
        self.index += self.whole;
        self.fraction += self.remainder;
        if self.fraction >= self.denominator {
            self.fraction -= self.denominator;
            self.index += 1;
        }
        if self.index >= self.extent {
            self.index -= self.extent;
        }
        current as i32
    }
}

// Image and destination rows share a byte boundary. Black bits clear the underlay.
#[inline(never)]
unsafe fn replay_aligned_mask(image: Image, visible: Rect, t: &GlyphTarget, bytes: &mut [u8]) {
    let pitch = usize::from(image.width).div_ceil(8);
    let x = visible.x as usize / 8;
    let source_y = (visible.y - image.rect.y) as usize;
    let target_y = (i32::from(visible.y) - t.origin_y) as usize;
    let tail = 0xffu8 << ((8 - (image.width & 7)) & 7);
    let source =
        slice::from_raw_parts(image.bits.add(source_y * pitch), visible.h as usize * pitch);
    for (source, dest) in source
        .chunks_exact(pitch)
        .zip(bytes[target_y * t.stride as usize..].chunks_exact_mut(t.stride as usize))
    {
        let dest = &mut dest[x..x + pitch];
        let (last, full) = dest.split_last_mut().unwrap();
        for (d, s) in full.iter_mut().zip(source) {
            *d &= !s;
        }
        *last &= !(source[pitch - 1] & tail);
    }
}

// Integer enlargement repeats each source run across a rectangle. Clip only the visible runs.
unsafe fn enlarged_mask(image: Image, visible: Rect, sx: i32, sy: i32, surface: &mut Surface<'_>) {
    let x0 = i32::from(image.rect.x);
    let y0 = i32::from(image.rect.y);
    let area = as_clip(visible);
    let pitch = usize::from(image.width).div_ceil(8);
    let first = (area.left - x0) / sx;
    let end = (area.right - x0 + sx - 1) / sx;
    for y in (area.top - y0) / sy..(area.bottom - y0 + sy - 1) / sy {
        let row = image.bits.add(y as usize * pitch);
        let top = area.top.max(y0 + y * sy);
        let height = area.bottom.min(y0 + (y + 1) * sy) - top;
        let mut start = None;
        for x in first..=end {
            let black = x < end && (*row.add(x as usize / 8) & (0x80 >> (x & 7))) != 0;
            if black {
                start.get_or_insert(x);
            } else if let Some(left) = start.take() {
                let left = area.left.max(x0 + left * sx);
                surface.fill(left, top, area.right.min(x0 + x * sx) - left, height, true);
            }
        }
    }
}

#[optimize(speed)]
pub(crate) unsafe fn draw_image(image: Image, t: &GlyphTarget, bytes: &mut [u8]) {
    let Some(v) = visible(t).and_then(|r| clipped(as_clip(image.rect), r)) else {
        return;
    };
    if t.scanning != 0 {
        return;
    }
    if t.orientation == 3
        && image.mode == 0
        && image.rotation == 0
        && image.flags == 0
        && image.rect.x & 7 == 0
        && v.x == image.rect.x
        && v.w == image.rect.w
        && image.rect.w as u16 == image.width
        && image.rect.h as u16 == image.height
    {
        replay_aligned_mask(image, v, t, bytes);
        return;
    }
    let mut surface = Surface::from_validated(t, bytes);
    let (sw, sh) = (i32::from(image.width), i32::from(image.height));
    let (w, h) = if image.rotation & 1 == 0 {
        (sw, sh)
    } else {
        (sh, sw)
    };
    let rect = as_clip(image.rect);
    let (rw, rh) = (i32::from(image.rect.w), i32::from(image.rect.h));
    if image.mode == 1
        && image.rotation == 0
        && image.flags == 0
        && rw > sw
        && rh > sh
        && rw % sw == 0
        && rh % sh == 0
    {
        enlarged_mask(image, v, rw / sw, rh / sh, &mut surface);
        return;
    }
    let (dw, dh) = match image.mode {
        1 => (rw, rh),
        2 | 3 => {
            let a = rw * 256 / w;
            let b = rh * 256 / h;
            let scale = if image.mode == 2 { a.min(b) } else { a.max(b) };
            (
                ((i64::from(w) * i64::from(scale)) >> 8) as i32,
                ((i64::from(h) * i64::from(scale)) >> 8) as i32,
            )
        }
        4 => (rw, rh),
        5 => (rw, rh.min(h)),
        6 => (rw.min(w), rh),
        _ => (w, h),
    };
    if dw <= 0 || dh <= 0 {
        return;
    }
    let (x0, y0) = if image.mode >= 4 {
        (rect.left, rect.top)
    } else {
        (rect.left + (rw - dw) / 2, rect.top + (rh - dh) / 2)
    };
    let bounds = as_clip(v);
    let first_x = bounds.left.max(x0);
    let last_x = bounds.right.min(x0 + dw);
    let first_y = bounds.top.max(y0);
    let last_y = bounds.bottom.min(y0 + dh);
    if first_x >= last_x || first_y >= last_y {
        return;
    }
    let columns = ImageAxis::new(first_x - x0, w, dw, image.mode >= 4);
    let mut rows = ImageAxis::new(first_y - y0, h, dh, image.mode >= 4);
    for y in first_y..last_y {
        let sy = rows.take();
        let mut column = columns;
        let mut start = first_x;
        let mut ink = None;
        for x in first_x..last_x {
            let sx = column.take();
            let (sx, sy) = match image.rotation {
                1 => (sy, sh - 1 - sx),
                2 => (sw - 1 - sx, sh - 1 - sy),
                3 => (sw - 1 - sy, sx),
                _ => (sx, sy),
            };
            let bit = (*image.bits.add((sy * ((sw + 7) / 8) + sx / 8) as usize)
                & (0x80 >> (sx & 7)))
                != 0;
            let next = if image.flags & 4 != 0 {
                Some(!bit)
            } else {
                (bit != (image.flags & 1 != 0)).then_some(image.flags & 2 == 0)
            };
            if ink != next {
                if let Some(black) = ink {
                    surface.fill(start, y, x - start, 1, black);
                }
                start = x;
                ink = next;
            }
        }
        if let Some(black) = ink {
            surface.fill(start, y, last_x - start, 1, black);
        }
    }
}
fn draw_triangle(tri: Triangle, paint: u8, t: &GlyphTarget, bytes: &mut [u8]) {
    let Some(r) = visible(t) else { return };
    let mut surface = unsafe { Surface::from_validated(t, bytes) };
    let c = tri.coordinates.map(i32::from);
    let v = as_clip(r);
    for y in v.top.max(c[1].min(c[3]).min(c[5]) + 1)..v.bottom.min(c[1].max(c[3]).max(c[5]) + 1) {
        let mut hits = [0i32; 2];
        let mut used = 0;
        for (i, j) in [(0, 4), (2, 0), (4, 2)] {
            if (c[i + 1] < y && c[j + 1] >= y) || (c[j + 1] < y && c[i + 1] >= y) {
                hits[used] = c[i]
                    + ((i64::from(y - c[i + 1]) * i64::from(c[j] - c[i]))
                        / i64::from(c[j + 1] - c[i + 1])) as i32;
                used += 1;
            }
        }
        if used == 2 {
            let left = hits[0].min(hits[1]);
            surface.fill(left, y, (hits[0] - hits[1]).abs() + 1, 1, paint == 0);
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_image(
    plan: &mut Plan,
    image: &Image,
    clip: Clip,
    orientation: u8,
    borrow: bool,
) {
    if !plan.failed {
        let storage = if borrow {
            ImageStorage::Borrow
        } else {
            ImageStorage::Copy
        };
        plan.failed = plan.image(*image, clip, orientation, storage).is_none();
    }
}
/// Returns zeroed MSB-first coverage for the visible, decoded source. The caller
/// finishes writing before publication. The plan owns the allocation on every exit.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_stage_mask(
    plan: &mut Plan,
    rect: Rect,
    orientation: u8,
    white: bool,
) -> *mut u8 {
    if plan.failed || rect.w <= 0 || rect.h <= 0 {
        return ptr::null_mut();
    }
    let image = Image {
        bits: ptr::null(),
        rect,
        width: rect.w as u16,
        height: rect.h as u16,
        mode: 0,
        rotation: 0,
        flags: u8::from(white) << 1,
    };
    if let Some(data) = plan.image(image, as_clip(rect), orientation, ImageStorage::Stage) {
        data
    } else {
        plan.refuse();
        ptr::null_mut()
    }
}
/// The caller's scratch is live only after it has emitted all its records.
#[no_mangle]
pub extern "C" fn xp_ui_plan_workspace(plan: &mut Plan, bytes: usize) -> bool {
    let metadata = size_of::<Plan>() + usize::from(plan.arena.count) * (PAGE + 8);
    if bytes > plan.budget.saturating_sub(metadata) {
        plan.refuse();
    }
    !plan.failed
}
#[no_mangle]
pub extern "C" fn xp_ui_plan_refuse(plan: &mut Plan) {
    plan.refuse();
}
#[no_mangle]
pub extern "C" fn xp_ui_plan_triangle(
    plan: &mut Plan,
    tri: Triangle,
    clip: Clip,
    orientation: u8,
    paint: u8,
) {
    if !plan.failed {
        plan.failed = plan.triangle(tri, clip, orientation, paint).is_none();
    }
}

#[repr(C)]
pub struct Recorder {
    pub(crate) context: *mut core::ffi::c_void,
    pub(crate) valid: Option<unsafe extern "C" fn(*mut core::ffi::c_void, u32, u32) -> bool>,
    pub(crate) resource: Option<
        unsafe extern "C" fn(
            *mut core::ffi::c_void,
            *mut Plan,
            &Command,
            Rect,
            *const u8,
            usize,
        ) -> bool,
    >,
    pub(crate) preview: *mut crate::app::status_preview::Draw,
}
struct RecordScene<'a> {
    plan: *mut Plan,
    callbacks: &'a Recorder,
    complete: u16,
    pending: u16,
    last_run_count: u16,
    orientation: u8,
}
impl xp_ui::draw::Sink for RecordScene<'_> {
    fn resource_valid(&mut self, id: u32, generation: u32) -> bool {
        self.callbacks
            .valid
            .is_some_and(|f| unsafe { f(self.callbacks.context, id, generation) })
    }
    fn paint(&mut self, cmd: &Command, clip: Rect, text: &[u8]) {
        unsafe {
            if (*self.plan).failed
                || ((clip.w <= 0 || clip.h <= 0) && cmd.kind != Kind::Clear as u8)
            {
                return;
            }
            let ok = match Kind::from_byte(cmd.kind) {
                Some(Kind::Fill | Kind::Line | Kind::Triangle | Kind::Stroke | Kind::InkShade) => {
                    (*self.plan)
                        .shape(cmd, as_clip(clip), self.orientation)
                        .is_some()
                }
                Some(Kind::Clear) => (*self.plan).clear(0xff).is_some(),
                _ => self.callbacks.resource.is_some_and(|f| {
                    f(
                        self.callbacks.context,
                        self.plan,
                        cmd,
                        clip,
                        text.as_ptr(),
                        text.len(),
                    )
                }),
            };
            // A status caption and its reader preview are one admission unit.
            let ok = ok
                && self
                    .callbacks
                    .preview
                    .as_mut()
                    .is_none_or(|draw| !draw.requested() || draw.record(&mut *self.plan));
            if !ok {
                (*self.plan).refuse();
            } else if !(*self.plan).failed {
                self.complete = (*self.plan).last;
                let arena = &(*self.plan).arena;
                self.pending = arena.pending;
                if self.complete != END {
                    let h = arena.get::<Header>(self.complete);
                    if h.kind == TEXT {
                        self.last_run_count = arena.get::<Run>(h.payload).count;
                    }
                }
            }
        }
    }
}
/// Only a standalone list can display a prefix. Drop the entire unfinished
/// command, including any open group, and keep ownership until plan drop.
/// Out of line: this runs after the recording, so its copies must not lie under it.
#[inline(never)]
unsafe fn keep_prefix(p: &mut Plan, complete: u16, pending: u16, last_run_count: u16) -> bool {
    if !p.failed || complete == END || p.arena.get::<Header>(p.first).kind != CLEAR {
        return false;
    }
    let mut last = p.arena.get::<Header>(complete);
    // A refused Files command may have extended the previous text run.
    if p.arena.pending != END {
        p.arena.pending = pending;
        if last.kind == TEXT && last_run_count != 0 {
            let mut run = p.arena.get::<Run>(last.payload);
            run.count = last_run_count;
            p.arena.change(last.payload, run);
        }
    }
    last.next = END;
    p.arena.change(complete, last);
    p.last = complete;
    p.failed = false;
    true
}
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_ui_plan_scene(
    plan: *mut Plan,
    view: &xp_ui::ffi::SceneView,
    orientation: u8,
    clip: Clip,
    callbacks: &Recorder,
    truncated: Option<&mut bool>,
) -> bool {
    let Some(owner) = plan.as_ref() else {
        return false;
    };
    if orientation > 3 || owner.failed {
        (*plan).refuse();
        return false;
    }
    let viewport = clipped(clip, viewport(owner, orientation)).unwrap_or_default();
    let mut sink = RecordScene {
        plan,
        callbacks,
        complete: END,
        pending: END,
        last_run_count: 0,
        orientation,
    };
    if xp_ui::ffi::record(view, viewport, &mut sink).is_err() {
        (*plan).refuse();
        return false;
    }
    if let Some(truncated) = truncated {
        if keep_prefix(&mut *plan, sink.complete, sink.pending, sink.last_run_count) {
            *truncated = true;
        }
    }
    !(*plan).failed
}

// A slab offset counts device bytes. Native shipping probes keep each offset
// and allocation boundary, with room for wide pointers at the same index.
#[cfg(not(all(crust_shipping, target_pointer_width = "64")))]
use core::{
    marker::Copy as Record,
    mem::{align_of as record_align, size_of as record_size},
};
#[cfg(not(all(crust_shipping, target_pointer_width = "64")))]
type CellByte = MaybeUninit<u8>;

#[cfg(all(crust_shipping, target_pointer_width = "64"))]
use native_layout::{record_align, record_size, Record};
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
type CellByte = MaybeUninit<u16>;

#[cfg(all(crust_shipping, target_pointer_width = "64"))]
mod native_layout {
    use super::*;

    pub(super) trait Record: Copy {
        const SIZE: usize = size_of::<Self>();
        const ALIGN: usize = align_of::<Self>();
    }
    impl Record for Header {}
    impl Record for StoredClip {}
    impl Record for Shape {}
    impl Record for Run {}
    impl Record for RunPosition {}
    impl Record for Triangle {}
    macro_rules! pointers {
        ($ty:ty, $bytes:expr) => {
            impl Record for $ty {
                const SIZE: usize = $bytes;
                const ALIGN: usize = 4;
            }
        };
    }
    pointers!(Descriptor, 12);
    pointers!(Pending, 12);
    pointers!(Group, 12);
    pointers!(Layer, 20);
    pointers!(ImageRecord, 24);

    pub(super) fn record_size<T: Record>() -> usize {
        const { assert!(size_of::<T>() <= T::SIZE * size_of::<CellByte>()) };
        T::SIZE
    }
    pub(super) fn record_align<T: Record>() -> usize {
        const { assert!(align_of::<T>() <= T::ALIGN * size_of::<CellByte>()) };
        T::ALIGN
    }
}
