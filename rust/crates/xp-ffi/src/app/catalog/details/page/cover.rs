//! The renderer needs full-width rows at absolute panel coordinates. Only the
//! byte-aligned part under the cover survives in the recorded picture.
use super::{Raw, Rect};
use crate::library::card::{xp_card_free, xp_card_zeroed, Card};
use core::{
    ffi::{c_char, CStr},
    ptr::{self, NonNull},
    slice,
};

unsafe extern "C" {
    fn xp_native_details_bounds(rect: &Rect, out: *mut i32) -> i32;
    fn xp_native_details_cover(
        path: *const c_char,
        rect: &Rect,
        crop: *mut u8,
        y: i32,
        rows: i32,
    ) -> bool;
    fn xp_native_details_slot(surface: Raw) -> *mut Raw;
}

struct Block(NonNull<u8>);
impl Block {
    fn new(bytes: usize) -> Option<Self> {
        NonNull::new(xp_card_zeroed(bytes)).map(Self)
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: only Block owns this allocation from xp_card_zeroed.
        unsafe { xp_card_free(self.0.as_ptr()) }
    }
}

pub(super) struct Pixels {
    bits: Block,
    pub(super) rect: Rect,
}
impl Pixels {
    pub(super) fn bits(&self) -> *mut u8 {
        self.bits.0.as_ptr()
    }
    #[inline(never)]
    pub(super) fn decode(path: &CStr, rect: &Rect) -> Option<Self> {
        if !(1..=128).contains(&rect.w) || !(1..=192).contains(&rect.h) {
            return None;
        }
        let mut bounds = [0; 4];
        // SAFETY: the renderer writes four physical coordinates and borrows rect.
        let stride = unsafe { xp_native_details_bounds(rect, bounds.as_mut_ptr()) };
        let [x0, y0, x1, y1] = bounds;
        if stride <= 0 || x0 < 0 || y0 < 0 || x1 < x0 || y1 < y0 || x1 / 8 >= stride {
            return None;
        }
        let stride = stride as usize;
        let left = x0 as usize / 8;
        let width = x1 as usize / 8 + 1 - left;
        let rows = (y1 - y0).checked_add(1)?;
        let target = Rect {
            x: i16::try_from(left * 8).ok()?,
            y: i16::try_from(y0).ok()?,
            w: i16::try_from(width.checked_mul(8)?).ok()?,
            h: i16::try_from(rows).ok()?,
        };
        let full = stride.checked_mul(rows as usize)?;
        let size = width.checked_mul(rows as usize)?;
        if full > isize::MAX as usize {
            return None;
        }
        let crop = Block::new(full);
        let bits = Block::new(size)?;
        let crop = crop?;
        // SAFETY: the plane has rows complete scanlines. The decoder borrows it
        // synchronously. The two allocations are disjoint and live through the copy.
        unsafe {
            let plane = slice::from_raw_parts_mut(crop.0.as_ptr(), full);
            plane.fill(0xff);
            if !xp_native_details_cover(path.as_ptr(), rect, plane.as_mut_ptr(), y0, rows) {
                return None;
            }
            let output = slice::from_raw_parts_mut(bits.0.as_ptr(), size);
            for (src, dst) in plane
                .chunks_exact(stride)
                .zip(output.chunks_exact_mut(width))
            {
                dst.copy_from_slice(&src[left..left + width]);
            }
        }
        Some(Self { bits, rect: target })
    }
}

// The render lock serializes page and replay destruction. The first to go
// disconnects the two. Only a replay that outlives the page removes its file.
struct Link {
    slot: *mut Raw,
    path: *const u8,
}
pub(super) struct Loan(Option<Block>);
impl Loan {
    pub(super) unsafe fn take(surface: Raw) -> Option<Self> {
        // SAFETY: the locked live surface owns a writable slot for temporary covers.
        unsafe {
            let slot = xp_native_details_slot(surface);
            if slot.is_null() {
                return Some(Self(None));
            }
            if !(*slot).is_null() {
                return None;
            }
            let block = Block::new(core::mem::size_of::<Link>())?;
            // The native byte-array allocator provides pointer alignment.
            let link = block.0.cast::<Link>().as_ptr();
            link.write(Link {
                slot,
                path: ptr::null(),
            });
            *slot = link.cast();
            Some(Self(Some(block)))
        }
    }
    pub(super) unsafe fn set_path(&mut self, path: *const u8) {
        if let Some(block) = &self.0 {
            // SAFETY: take initialized the link. Kept keeps the copied C string
            // stationary until after the Loan field drops.
            unsafe {
                (*block.0.cast::<Link>().as_ptr()).path = path;
            }
        }
    }
}
pub(crate) unsafe fn detach(surface: Raw) -> bool {
    // SAFETY: called once before destroying the locked surface. An earlier
    // Loan drop already cleared the slot if the replay ended first.
    unsafe {
        let slot = xp_native_details_slot(surface);
        if slot.is_null() || (*slot).is_null() {
            return false;
        }
        (*(*slot).cast::<Link>()).slot = ptr::null_mut();
        true
    }
}
impl Drop for Loan {
    fn drop(&mut self) {
        let Some(block) = &self.0 else { return };
        // SAFETY: take initialized this link. A live slot is pinned by the
        // render lock. Kept drops this loan before its NUL-terminated texts.
        unsafe {
            let link = block.0.cast::<Link>().as_ref();
            if !link.slot.is_null() {
                *link.slot = ptr::null_mut();
            } else if !link.path.is_null() {
                let path = CStr::from_ptr(link.path.cast()).to_bytes_with_nul();
                let card = Card::<0>::new();
                if path.len() > 1 && card.exists(path) {
                    card.remove(path);
                }
            }
        }
    }
}
