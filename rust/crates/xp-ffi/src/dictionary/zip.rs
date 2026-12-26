extern crate alloc;
use super::{abi::*, File};
use alloc::vec::Vec;

const READ: u8 = XP_DICTIONARY_ZIP_READ_ERROR;
const BAD: u8 = XP_DICTIONARY_ZIP_DECOMPRESS;
#[repr(C)]
#[derive(Default)]
pub(super) struct Info {
    data_offset: u32,
    total_size: u32,
    chunk_length: u16,
    valid: bool,
}
pub(super) trait Offsets {
    fn reserve(&mut self, count: usize) -> bool;
    fn push(&mut self, offset: u32);
}

struct Index<'a> {
    zip: &'a Zip,
    offsets: Vec<u32>,
}

impl Offsets for Index<'_> {
    fn reserve(&mut self, count: usize) -> bool {
        let available = (self.zip.heap)();
        available >= count * 4 + 1024 && self.offsets.try_reserve_exact(count).is_ok()
    }
    fn push(&mut self, offset: u32) {
        self.offsets.push(offset);
    }
}

pub(super) fn parse(file: &File, info: &mut Info, table: &mut impl Offsets) -> Result<(), u8> {
    let mut header = [0; 10];
    if file.read(&mut header) != 10 {
        return Err(READ);
    }
    if header[..3] != [0x1f, 0x8b, 8] || header[3] & 4 == 0 {
        return Err(BAD);
    }
    let flags = header[3];
    let xlen = u32::from(file.le16().ok_or(READ)?);
    let mut extra = 0;
    let mut found = false;
    while extra + 4 <= xlen {
        let mut sub = [0; 4];
        if file.read(&mut sub) != 4 {
            return Err(READ);
        }
        extra += 4;
        let len = u32::from(u16::from_le_bytes([sub[2], sub[3]]));
        if extra + len > xlen {
            return Err(BAD);
        }
        if sub[..2] == *b"RA" {
            if found || len < 6 {
                return Err(BAD);
            }
            let version = file.le16().ok_or(READ)?;
            let chunk = file.le16().ok_or(READ)?;
            let count = file.le16().ok_or(READ)?;
            extra += 6;
            if version != 1
                || chunk == 0
                || count == 0
                || count > 8192
                || len != 6 + u32::from(count) * 2
            {
                return Err(BAD);
            }
            info.chunk_length = chunk;
            if !table.reserve(usize::from(count) + 1) {
                return Err(XP_DICTIONARY_ZIP_LOW_MEMORY);
            }
            table.push(0);
            let mut cumulative = 0;
            for _ in 0..count {
                cumulative += u32::from(file.le16().ok_or(READ)?);
                extra += 2;
                table.push(cumulative);
            }
            found = true;
        } else {
            if !file.seek(file.tell().wrapping_add(len as usize)) {
                return Err(READ);
            }
            extra += len;
        }
    }
    if extra != xlen || !found {
        return Err(BAD);
    }
    for mask in [8, 16] {
        if flags & mask != 0 {
            while file.byte().ok_or(READ)? != 0 {}
        }
    }
    if flags & 2 != 0 {
        let mut crc = [0; 2];
        if file.read(&mut crc) != 2 {
            return Err(READ);
        }
    }
    info.data_offset = file.tell() as u32;
    let size = file.size() as u32;
    if size < 4 {
        return Err(BAD);
    }
    if !file.seek((size - 4) as usize) {
        return Err(READ);
    }
    let mut raw = [0; 4];
    if file.read(&mut raw) != 4 {
        return Err(READ);
    }
    info.total_size = u32::from_le_bytes(raw);
    if info.total_size == 0 {
        return Err(BAD);
    }
    info.valid = true;
    Ok(())
}
impl Index<'_> {
    fn range(&self, info: &Info, offset: u32, size: u32) -> Result<(), u8> {
        let offsets = &self.offsets;
        let count = offsets.len();
        if offset > info.total_size
            || size > info.total_size - offset
            || info.chunk_length == 0
            || count < 2
        {
            return Err(READ);
        }
        let length = u32::from(info.chunk_length);
        let start = offset / length;
        let end = (offset + size - 1) / length;
        if end as usize + 1 >= count {
            return Err(READ);
        }

        let mut remaining = size;
        for chunk in start..=end {
            let mut out = length;
            if chunk as usize == count - 2 {
                out = info.total_size.wrapping_sub(chunk.wrapping_mul(length));
            }
            if out == 0 || out > length {
                out = length;
            }
            let local = if chunk == start { offset % length } else { 0 };
            let take = remaining.min(out.wrapping_sub(local));
            let at = chunk as usize;
            self.zip.chunk(
                info.data_offset.wrapping_add(offsets[at]),
                offsets[at + 1].wrapping_sub(offsets[at]),
                local,
                take,
            )?;
            remaining -= take;
            if remaining == 0 {
                return Ok(());
            }
        }
        Err(BAD)
    }
}

pub(super) fn refill(
    file: &File,
    remaining: &mut u32,
    failed: &mut bool,
    buffer: &mut [u8],
) -> usize {
    if *remaining == 0 {
        return 0;
    }
    let count = (*remaining as usize).min(buffer.len());
    let n = file.read(&mut buffer[..count]);
    if n <= 0 {
        *failed = true;
        return 0;
    }
    *remaining -= n as u32;
    n as usize
}

#[repr(C)]
pub(super) struct Zip {
    input: File,
    output: File,
    heap: extern "C" fn() -> usize,
    allocate: unsafe extern "C" fn(usize) -> *mut u8,
    release: unsafe extern "C" fn(*mut u8),
}

use xp_core::inflate::{SmallInflateState, WINDOW_SEGMENTS, WINDOW_SEGMENT_BYTES};
const OOM: u8 = XP_DICTIONARY_ZIP_LOW_MEMORY;

struct Buffer<'a, const N: usize>(&'a Zip, *mut u8);
impl<const N: usize> Buffer<'_, N> {
    fn bytes(&mut self) -> &mut [u8; N] {
        // SAFETY: buffer() allocated exactly N zeroed bytes for this unique owner.
        unsafe { &mut *self.1.cast() }
    }
}
impl<const N: usize> Drop for Buffer<'_, N> {
    fn drop(&mut self) {
        // SAFETY: this owner releases one successful allocation exactly once.
        unsafe { (self.0.release)(self.1) }
    }
}
impl Zip {
    fn buffer<const N: usize>(&self) -> Result<Buffer<'_, N>, u8> {
        // SAFETY: the allocator returns unique zeroed bytes or null.
        let ptr = unsafe { (self.allocate)(N) };
        if ptr.is_null() {
            Err(OOM)
        } else {
            Ok(Buffer(self, ptr))
        }
    }

    fn chunk(&self, at: u32, size: u32, discard: u32, count: u32) -> Result<(), u8> {
        if count == 0 {
            return Ok(());
        }
        // Take the four large blocks first, before the decoder and output scratch.
        let segment = || self.buffer::<WINDOW_SEGMENT_BYTES>();
        let mut window = [segment()?, segment()?, segment()?, segment()?];
        let mut source = self.buffer::<{ core::mem::size_of::<Source>() }>()?;
        if !self.input.seek(at as usize) {
            return Err(READ);
        }
        // SAFETY: this zeroed allocation has Source size and alignment. Initialize
        // the decoder in place before borrowing it, without a large stack temporary.
        let source = unsafe { source.init_source(size) };
        let mut buf = self.buffer()?;
        Chunk {
            input: &self.input,
            source,
            window: window.each_mut().map(Buffer::bytes),
        }
        .copy(discard, count, buf.bytes(), &self.output)
    }
}

impl Buffer<'_, { core::mem::size_of::<Source>() }> {
    unsafe fn init_source(&mut self, size: u32) -> &mut Source {
        let ptr = self.1.cast::<Source>();
        SmallInflateState::init_in_place(core::ptr::addr_of_mut!((*ptr).state), false);
        (*ptr).remaining = size;
        &mut *ptr
    }
}

// The HAL supplies zero-initialized, suitably aligned byte arrays. Keep the
// inflater and input together, off the loop stack, until the slice completes.
#[repr(C)]
struct Source {
    state: SmallInflateState,
    bytes: [u8; 2048],
    remaining: u32,
    cursor: usize,
    available: usize,
    position: usize,
    failed: bool,
    exhausted: bool,
    finished: bool,
}
struct Chunk<'a> {
    input: &'a File,
    source: &'a mut Source,
    window: [&'a mut [u8; WINDOW_SEGMENT_BYTES]; WINDOW_SEGMENTS],
}
impl Chunk<'_> {
    fn copy(
        &mut self,
        discard: u32,
        count: u32,
        scratch: &mut [u8; XP_DICTIONARY_ZIP_OUTPUT_BYTES],
        output: &File,
    ) -> Result<(), u8> {
        for (mut remaining, write) in [(discard, false), (count, true)] {
            while remaining > 0 {
                let n = remaining.min(scratch.len() as u32);
                let part = &mut scratch[..n as usize];
                self.read(part)?;
                if write && !output.write(part) {
                    return Err(READ);
                }
                remaining -= n;
            }
        }
        Ok(())
    }

    fn read(&mut self, mut out: &mut [u8]) -> Result<(), u8> {
        let s = &mut *self.source;
        while !out.is_empty() && !s.finished {
            if s.available == 0 && !s.exhausted {
                s.available = refill(self.input, &mut s.remaining, &mut s.failed, &mut s.bytes);
                s.cursor = 0;
                s.exhausted = s.available == 0;
            }
            let start = s.position;
            let (status, used, written) = s.state.step_segmented(
                &s.bytes[s.cursor..s.cursor + s.available],
                !s.exhausted,
                self.window.each_mut().map(|p| &mut **p),
                start,
                out.len(),
            );
            s.cursor += used;
            s.available -= used;
            let segment = &self.window[start / WINDOW_SEGMENT_BYTES];
            let pos = start % WINDOW_SEGMENT_BYTES;
            out[..written].copy_from_slice(&segment[pos..pos + written]);
            out = &mut out[written..];
            s.position = (start + written) % (WINDOW_SEGMENTS * WINDOW_SEGMENT_BYTES);
            s.finished = status == 1;
            if status < 0
                || (!s.finished && used == 0 && written == 0 && (s.available != 0 || s.exhausted))
            {
                return Err(if s.failed { READ } else { BAD });
            }
        }
        if out.is_empty() {
            Ok(())
        } else {
            Err(if s.failed { READ } else { BAD })
        }
    }
}

/// # Safety
/// The two files stay live and distinct. Allocation returns zeroed memory
/// aligned for Source, released through the paired native array deleter.
pub(super) unsafe fn xp_dictionary_extract(zip: *const Zip, offset: u32, size: u32) -> u8 {
    if size == 0 {
        return XP_DICTIONARY_ZIP_OK;
    }
    let zip = &*zip;
    let mut index = Index {
        zip,
        offsets: Vec::new(),
    };
    let mut info = Info::default();
    parse(&zip.input, &mut info, &mut index)
        .and_then(|()| index.range(&info, offset, size))
        .err()
        .unwrap_or(XP_DICTIONARY_ZIP_OK)
}
