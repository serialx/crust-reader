//! Values that identify a committed painter stream independently of its arena.
use super::*;

pub(crate) struct Signature(u32);
impl Signature {
    #[inline(always)]
    #[optimize(speed)]
    fn byte(&mut self, byte: u8) {
        self.0 = (self.0 ^ u32::from(byte)).wrapping_mul(16777619);
    }
    #[optimize(speed)]
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.byte(byte);
        }
    }
    #[inline(always)]
    #[optimize(speed)]
    fn coordinate(&mut self, value: i16) {
        let [lo, hi] = value.to_le_bytes();
        self.byte(lo);
        self.byte(hi);
    }
    #[optimize(speed)]
    pub(crate) fn rect(&mut self, r: Rect) {
        self.coordinate(r.x);
        self.coordinate(r.y);
        self.coordinate(r.w);
        self.coordinate(r.h);
    }
    #[optimize(speed)]
    pub(crate) unsafe fn coverage(&mut self, bits: *const u8, count: usize) {
        let whole = count / 8;
        // Artwork occupies most of a Home signature. Fold four bytes per loop.
        let (words, tail) = slice::from_raw_parts(bits, whole).as_chunks::<4>();
        for word in words {
            self.byte(word[0]);
            self.byte(word[1]);
            self.byte(word[2]);
            self.byte(word[3]);
        }
        self.bytes(tail);
        let rem = count % 8;
        if rem != 0 {
            self.bytes(&[bits.add(whole).read() & (0xff << (8 - rem))]);
        }
    }
}

#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_ui_plan_signature(plan: &Plan, seed: u32) -> u32 {
    if !plan.replayable() {
        return seed;
    }
    let mut hash = Signature(seed);
    hash.bytes(&plan.width.to_le_bytes());
    hash.bytes(&plan.height.to_le_bytes());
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
        if h.native.h == 0 {
            continue;
        }
        record(plan, h, &mut hash);
    }
    hash.0
}

#[optimize(speed)]
unsafe fn glyph(
    plan: &Plan,
    run: &Run,
    i: u16,
    style: u8,
    clip: Rect,
    hash: &mut Signature,
) -> (i16, Bitmap) {
    let pos = plan
        .arena
        .get::<RunPosition>(run.positions + i * size_of::<RunPosition>() as u16);
    let bitmap = plan
        .arena
        .get::<Descriptor>(run.descriptor_page + u16::from(pos.descriptor_word) * 4)
        .bitmap;
    hash.bytes(&[TEXT, style]);
    hash.rect(clip);
    hash.coordinate(run.left + i16::from(pos.dx));
    hash.coordinate(run.top + i16::from(pos.dy));
    hash.bytes(&[
        bitmap.width,
        bitmap.height,
        bitmap.two_bit as u8,
        bitmap.kind as u8,
    ]);
    hash.coverage(
        bitmap.bits,
        usize::from(bitmap.width) * usize::from(bitmap.height) * (1 + usize::from(bitmap.two_bit)),
    );
    (run.top + i16::from(pos.dy), bitmap)
}

#[optimize(speed)]
unsafe fn record(plan: &Plan, h: Header, hash: &mut Signature) {
    if h.kind == CLEAR {
        hash.bytes(&[CLEAR, h.payload as u8]);
        return;
    }
    let clip = plan.arena.get::<StoredClip>(h.clip).rect;
    if h.kind == TEXT {
        let run = plan.arena.get::<Run>(h.payload);
        for i in 0..run.count {
            glyph(plan, &run, i, h.style, clip, hash);
        }
        return;
    }
    hash.bytes(&[h.kind, h.style]);
    hash.rect(clip);
    match h.kind {
        LAYER => {
            let layer = plan.arena.get::<Layer>(h.payload);
            (layer.signature)(layer.owner, hash);
        }
        IMAGE => {
            let image = plan.arena.get::<ImageRecord>(h.payload).image;
            hash.rect(image.rect);
            hash.bytes(&image.width.to_le_bytes());
            hash.bytes(&image.height.to_le_bytes());
            hash.bytes(&[image.mode, image.rotation, image.flags]);
            let w = usize::from(image.width);
            for row in 0..usize::from(image.height) {
                hash.coverage(image.bits.add(row * w.div_ceil(8)), w);
            }
        }
        POLYGON => {
            for v in plan.arena.get::<Triangle>(h.payload).coordinates {
                hash.bytes(&v.to_le_bytes());
            }
        }
        _ => {
            let shape = plan.arena.get::<Shape>(h.payload);
            hash.rect(shape.rect);
            hash.bytes(&[shape.radius, shape.width, shape.corners]);
        }
    }
}

// Fold resolved drawing commands in paint order into every byte column they reach.
// The existing record signature includes glyph pixels, selected layers and cover masks.
#[cfg(any(test, all(feature = "display-uc8253", crust_shipping)))]
#[optimize(speed)]
pub(crate) unsafe fn plan_columns(plan: &Plan, seed: u32, columns: &mut [u32; 99]) -> bool {
    if !plan.replayable() || plan.width != 792 || plan.height != 528 {
        return false;
    }
    columns.fill(seed);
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
        if h.native.h == 0 || h.native.w == 0 {
            continue;
        }
        let first = i32::from(h.native.x);
        let end = first + i32::from(h.native.w);
        if first < 0 || end <= first || end > 792 {
            return false;
        }
        let mut fold = |start: i32, stop: i32, hash: Signature| {
            for col in &mut columns[start as usize / 8..(stop as usize).div_ceil(8)] {
                *col = (*col ^ hash.0).wrapping_mul(16777619);
            }
        };
        // Slab boundaries can split unchanged labels into different runs. In portrait,
        // each glyph's vertical extent maps directly to native byte columns.
        if h.kind == TEXT && h.orientation() == 0 && h.paint() & 2 == 0 {
            let run = plan.arena.get::<Run>(h.payload);
            let clip = plan.arena.get::<StoredClip>(h.clip).rect;
            for i in 0..run.count {
                let mut hash = Signature(2166136261);
                let (top, bitmap) = glyph(plan, &run, i, h.style, clip, &mut hash);
                let height = i32::from(bitmap.height);
                let height = match bitmap.kind {
                    PaintKind::Half => (height + 1) / 2,
                    PaintKind::SmallCaps => (height * 3 + 3) / 4,
                    _ => height,
                };
                let y = i32::from(top);
                fold(first.max(y), end.min(y + height), hash);
            }
        } else {
            let mut hash = Signature(2166136261);
            hash.rect(h.native);
            record(plan, h, &mut hash);
            fold(first, end, hash);
        }
    }
    true
}
