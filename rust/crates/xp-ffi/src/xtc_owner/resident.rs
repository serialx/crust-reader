extern crate alloc;

use super::{services, state, Destination, Owner, Services, XpXtcOwnerStorage};
use alloc::{boxed::Box, vec::Vec};
use core::{ptr, slice};
use xp_core::{book_io::xtc_reader, glyph::GlyphTarget, xtc};

const CHUNK: usize = 8192;
const MAX_BYTES: usize = 104544;
/// Plane 2 passes through this buffer. A chunk is a multiple of it.
const PIECE: usize = 1024;

pub struct Resident {
    chunks: Vec<Vec<u8>>,
    width: u16,
    height: u16,
    depth: u8,
    /// The chunks hold `plane 1 | plane 2` of a gray page: enough for pass 0 only.
    merged: bool,
}

/// # Safety
/// The owner and its HAL file are exclusively borrowed. A non-null generation
/// points to a writable seed, disjoint from the owner, for the source identity.
/// `merged` keeps one plane of a gray page. The file is read and hashed as without it.
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_xtc_resident_load(
    storage: *mut XpXtcOwnerStorage,
    index: u32,
    generation: *mut u32,
    merged: bool,
) -> *mut Resident {
    let owner = storage.cast::<Owner>();
    let state = state(owner);
    let io = services(owner);
    let (width, height, depth) = (state.width.get(), state.height.get(), state.depth.get());
    let size = xtc::bitmap_size(width, height, depth) as usize;
    if size == 0 {
        state.error.set(xtc::CORRUPTED_HEADER);
        return ptr::null_mut();
    }
    let merged = merged && depth == 2;
    let kept = if merged { size / 2 } else { size };
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    // Panel-size pages admit fragmented heap. Larger source pages retain stock's single allocation.
    let chunk_size = if size > MAX_BYTES { kept } else { CHUNK };
    if chunks.try_reserve_exact(kept.div_ceil(chunk_size)).is_err() {
        state.error.set(xtc_reader::MEMORY_ERROR);
        return ptr::null_mut();
    }
    let mut memory_failure = false;
    let mut digest = generation.as_ref().map_or(0, |seed| *seed) ^ index;
    let mut hash = |bytes: &[u8]| {
        for byte in bytes {
            digest = (digest ^ u32::from(*byte)).wrapping_mul(16_777_619);
        }
    };
    hash(&width.to_le_bytes());
    hash(&height.to_le_bytes());
    hash(&[depth]);
    let read = xtc_reader::load_with(state, &io, index, size, |payload| {
        if payload != size {
            return -1;
        }
        // The digest covers the bytes of the file in their order, before a merge.
        let mut fetch = |bytes: &mut Vec<u8>, n: usize| {
            bytes.clear();
            if bytes.try_reserve_exact(n).is_err() {
                memory_failure = true;
                return false;
            }
            if io.read_into(Destination::spare(&mut bytes.spare_capacity_mut()[..n])) != n as i32 {
                return false;
            }
            bytes.set_len(n);
            hash(bytes);
            true
        };
        for start in (0..kept).step_by(chunk_size) {
            let mut chunk = Vec::new();
            if !fetch(&mut chunk, chunk_size.min(kept - start)) {
                return -1;
            }
            chunks.push(chunk);
        }
        if merged {
            let mut piece = Vec::new();
            for start in (0..kept).step_by(PIECE) {
                if !fetch(&mut piece, PIECE.min(kept - start)) {
                    return -1;
                }
                let chunk = &mut chunks[start / chunk_size][start % chunk_size..];
                for (to, from) in chunk.iter_mut().zip(&piece) {
                    *to |= from;
                }
            }
        }
        size as i32
    });
    if read != size {
        if memory_failure {
            state.error.set(xtc_reader::MEMORY_ERROR);
        }
        return ptr::null_mut();
    }
    if let Some(seed) = generation.as_mut() {
        *seed = digest;
    }
    crate::app::stable_owner::allocate(|p: *mut Resident| {
        p.write(Resident {
            chunks,
            width,
            height,
            depth,
            merged,
        })
    })
    .map_or_else(
        || {
            state.error.set(xtc_reader::MEMORY_ERROR);
            ptr::null_mut()
        },
        Box::into_raw,
    )
}

/// # Safety
/// The page is resident and alive. The target owns this band's disjoint writable span.
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_xtc_resident_paint(page: &Resident, t: &GlyphTarget, pass: u8) -> bool {
    if !t.valid() || t.buffer.is_null() || t.strip == 0 || pass > 2 || page.merged && pass != 0 {
        return false;
    }
    let frame = slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize);
    // The large-page buffer is contiguous and may exceed a normal chunk.
    let single = (page.chunks.len() == 1).then(|| page.chunks[0].as_slice());
    // Both planes of a merged page read the same byte: pass 0 paints `a | b`.
    let plane = if page.merged {
        xtc::bitmap_size(page.width, page.height, page.depth) as usize / 2
    } else {
        usize::MAX
    };
    xp_ui::boot::xtc_band(
        t,
        frame,
        |i| {
            let i = if i < plane { i } else { i - plane };
            match single {
                Some(bytes) => bytes[i],
                None => page.chunks[i / CHUNK][i % CHUNK],
            }
        },
        [page.width, page.height],
        page.depth,
        pass,
    )
}

/// # Safety
/// The caller returns one successful load after detaching its display source.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_resident_drop(page: *mut Resident) {
    drop(Box::from_raw(page));
}
