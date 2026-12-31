// SAFETY(unsafe_code): The C font descriptor selects validated, immutable glyph planes. Stream bounds are checked before borrowing the bytes.
//! Borrowed mirrors of EpdFontData.h; layout checked on host and C3.

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub width: u8,
    pub height: u8,
    pub advance_x: u16,
    pub left: i16,
    pub top: i16,
    pub data_length: u16,
    pub data_offset: u32,
}

// Keep whole-word clears in the SD glyph loop, including the padding.
impl Default for Glyph {
    fn default() -> Self {
        // SAFETY: All fields are integers, for which zero is valid.
        unsafe { core::mem::zeroed() }
    }
}

pub type BuiltinGlyph = u32;

/// Mirrors EpdBuiltinPlanes. The group-map slot is free for compact faces,
/// since their groups are contiguous. All arrays are immutable in flash.
#[repr(C)]
pub struct BuiltinPlanes {
    pub bearings: core::ptr::NonNull<[i8; 2]>,
    pub offsets: core::ptr::NonNull<u16>,
    pub lengths: Option<core::ptr::NonNull<u8>>,
    pub model: Option<core::ptr::NonNull<[[u8; 3]; 2304]>>,
    pub stream_bytes: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub compressed_offset: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub glyph_count: u16,
    pub first_glyph_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Interval {
    pub first: u32,
    pub last: u32,
    pub offset: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct KernClass {
    pub codepoint: u16,
    pub class_id: u8,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct Ligature {
    pub pair: u32,
    pub ligature_cp: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FontData {
    pub bitmap: *const u8,
    pub glyph: *const Glyph,
    pub intervals: *const Interval,
    pub interval_count: u32,
    pub advance_y: u8,
    pub ascender: i32,
    pub descender: i32,
    pub is2_bit: bool,
    pub compact: bool,
    pub groups: *const Group,
    pub group_count: u16,
    pub glyph_to_group: *const u16,
    pub kern_left_classes: *const KernClass,
    pub kern_right_classes: *const KernClass,
    pub kern_left_codepoints: *const u16,
    pub kern_left_class_ids: *const u8,
    pub kern_right_codepoints: *const u16,
    pub kern_right_class_ids: *const u8,
    pub kern_matrix: *const i8,
    pub kern_row_offsets: *const u16,
    pub kern_sparse_cols: *const u8,
    pub kern_sparse_values: *const i8,
    pub kern_left_entry_count: u16,
    pub kern_right_entry_count: u16,
    pub kern_left_class_count: u8,
    pub kern_right_class_count: u8,
    pub ligature_pairs: *const Ligature,
    pub ligature_pair_count: u32,
    pub glyph_miss_handler:
        Option<unsafe extern "C" fn(*mut core::ffi::c_void, u32) -> *const Glyph>,
    pub glyph_miss_ctx: *mut core::ffi::c_void,
    pub coverage_handler: Option<unsafe extern "C" fn(*mut core::ffi::c_void, u32) -> bool>,
    pub vector_bitmap_handler:
        Option<unsafe extern "C" fn(*mut core::ffi::c_void, *const Glyph) -> *const u8>,
    pub kern_handler: Option<unsafe extern "C" fn(*mut core::ffi::c_void, u32, u32) -> i8>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Advance {
    pub codepoint: u32,
    pub advance_x: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct BmpInterval {
    pub first: u16,
    pub last: u16,
    pub offset: u16,
}

// A single zero fill avoids field-by-field stores when clearing the mini font.
impl Default for FontData {
    fn default() -> Self {
        // SAFETY: The empty descriptor has zero integer fields, false flags,
        // null raw pointers and None for each optional function pointer.
        unsafe { core::mem::zeroed() }
    }
}

impl FontData {
    /// The address identifies the original record even when its metrics are decoded.
    #[inline]
    #[optimize(speed)]
    pub fn record(&self, index: usize) -> *const core::ffi::c_void {
        if self.compact {
            self.glyph.cast::<BuiltinGlyph>().wrapping_add(index).cast()
        } else {
            self.glyph.wrapping_add(index).cast()
        }
    }

    /// # Safety
    /// This is a live record of this face, or a full glyph from its callback.
    #[inline]
    #[optimize(speed)]
    pub unsafe fn decode(&self, record: *const core::ffi::c_void) -> Glyph {
        // SAFETY: the descriptor selects the matching live table. Generation
        // validates every word, bearing index and direct offset before linking.
        unsafe {
            if !self.compact {
                return record.cast::<Glyph>().read();
            }
            let p = &*self.glyph_to_group.cast::<BuiltinPlanes>();
            let word = record.cast::<BuiltinGlyph>();
            let v = word.read();
            let w = v & 63;
            let h = (v >> 6) & 63;
            let [x, y] = *p.bearings.as_ptr().add((v >> 22) as usize);
            Glyph {
                width: w as u8,
                height: h as u8,
                advance_x: ((v >> 12) & 1023) as u16,
                left: x.into(),
                top: y.into(),
                data_length: if self.is2_bit {
                    (w * h).div_ceil(4)
                } else {
                    (w * h).div_ceil(8)
                } as u16,
                data_offset: if self.groups.is_null() {
                    let index = word.offset_from(self.glyph.cast());
                    u32::from(*p.offsets.as_ptr().offset(index))
                } else {
                    0
                },
            }
        }
    }

    /// # Safety
    /// A validated compact grouped face, in-range index and matching glyph.
    /// Output has room for its tight length and is exclusively borrowed.
    #[inline(never)]
    pub(super) unsafe fn unpack(&self, index: u32, glyph: &Glyph, out: *mut u8) -> bool {
        if glyph.data_length == 0 {
            return true;
        }
        let i = index as usize;
        // SAFETY: the immutable arrays have one anchor per 16 records and
        // one length per record. Check the stream end before taking a slice.
        unsafe {
            let p = &*self.glyph_to_group.cast::<BuiltinPlanes>();
            let (Some(lengths), Some(model)) = (p.lengths, p.model) else {
                return false;
            };
            let mut start = usize::from(*p.offsets.as_ptr().add(i / 16));
            let block = core::slice::from_raw_parts(lengths.as_ptr().add(i & !15), (i & 15) + 1);
            let Some((&len, prefix)) = block.split_last() else {
                return false;
            };
            for &n in prefix {
                start += usize::from(n);
            }
            if start + usize::from(len) > p.stream_bytes as usize {
                return false;
            }
            let input = core::slice::from_raw_parts(self.bitmap.add(start), usize::from(len));
            let dest = core::slice::from_raw_parts_mut(out, usize::from(glyph.data_length));
            super::stream::unpack(input, model.as_ref(), glyph.width, glyph.height, dest)
        }
    }

    /// # Safety
    /// The index belongs to this live font table.
    #[inline]
    pub unsafe fn glyph_at(&self, index: usize) -> Glyph {
        // SAFETY: the caller guarantees this record belongs to the live face.
        unsafe { self.decode(self.record(index)) }
    }
}
