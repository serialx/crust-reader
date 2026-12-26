// SAFETY(unsafe_code): the SDK lends mz_stream buffers and C allocator hooks to these three ABI entries.
//! Pinned SDK mz_stream ABI. The SDK owns the stream and its two allocator hooks.
use core::{
    ffi::{c_int, c_ulong, c_void},
    mem::size_of,
    ptr::{self, NonNull},
    slice,
};
use xp_core::inflate::{update_adler32, InflateState, WINDOW_SEGMENTS, WINDOW_SEGMENT_BYTES};

const WINDOW: usize = WINDOW_SEGMENTS * WINDOW_SEGMENT_BYTES;
const OK: i32 = 0;
const STREAM_END: i32 = 1;
const STREAM_ERROR: i32 = -2;
const DATA_ERROR: i32 = -3;
const MEM_ERROR: i32 = -4;
const BUF_ERROR: i32 = -5;
const PARAM_ERROR: i32 = -10000;

// lib/miniz/third_party/miniz.h and ContentProtection's third_party/miniz/miniz.h.
#[repr(C)]
pub struct Stream {
    next_in: *const u8,
    avail_in: u32,
    total_in: c_ulong,
    next_out: *mut u8,
    avail_out: u32,
    total_out: c_ulong,
    msg: Option<NonNull<u8>>,
    state: Option<NonNull<State>>,
    zalloc: Option<unsafe extern "C" fn(*mut c_void, usize, usize) -> *mut c_void>,
    zfree: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    opaque: Option<NonNull<c_void>>,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

struct State {
    decoder: InflateState,
    window: [u8; WINDOW],
    cursor: usize,
    pending: usize,
    status: i32,
    adler: u32,
}

extern "C" {
    fn malloc(bytes: usize) -> *mut c_void;
    fn free(data: *mut c_void);
}

extern "C" fn allocate(_: *mut c_void, count: usize, size: usize) -> *mut c_void {
    // SAFETY: malloc accepts any size and reports refusal with null.
    unsafe { malloc(count.wrapping_mul(size)) }
}

unsafe extern "C" fn release(_: *mut c_void, address: *mut c_void) {
    // SAFETY: paired with the SDK's malloc-compatible allocation.
    unsafe { free(address) }
}

/// # Safety
/// Null or an exclusive initialized SDK stream. Its allocator hook returns
/// null or exclusive aligned storage for the requested bytes.
#[no_mangle]
pub unsafe extern "C" fn mz_inflateInit2(stream: Option<&mut Stream>, bits: i32) -> i32 {
    let Some(s) = stream else { return STREAM_ERROR };
    if !matches!(bits, -15 | 15) {
        return PARAM_ERROR;
    }
    s.data_type = 0;
    s.adler = 0;
    s.msg = None;
    s.total_in = 0;
    s.total_out = 0;
    s.reserved = 0;
    let alloc = *s.zalloc.get_or_insert(allocate);
    s.zfree.get_or_insert(release);
    let opaque = s.opaque.map_or(ptr::null_mut(), NonNull::as_ptr);
    // SAFETY: paired SDK hook and opaque context. Allocate a single contiguous block.
    let Some(state) = NonNull::new(unsafe { alloc(opaque, 1, size_of::<State>()) }.cast::<State>())
    else {
        return MEM_ERROR;
    };
    let block = state.as_ptr();
    // SAFETY: exclusive aligned storage from the hook. Initialize in place so
    // neither the decoder nor the 32 KiB window lands on the task stack.
    unsafe {
        InflateState::init_in_place(&raw mut (*block).decoder, bits > 0);
        ptr::write_bytes(&raw mut (*block).window, 0, 1);
        (*block).cursor = 0;
        (*block).pending = 0;
        (*block).status = 0;
        (*block).adler = 1;
    }
    s.state = Some(state);
    OK
}

/// # Safety
/// Null or an exclusive SDK stream. State is live until End, and input and
/// output are disjoint and valid for their respective available lengths.
#[no_mangle]
pub unsafe extern "C" fn mz_inflate(stream: Option<&mut Stream>, flush: i32) -> i32 {
    let Some(s) = stream else { return STREAM_ERROR };
    if flush != 0
        || (s.next_in.is_null() && s.avail_in != 0)
        || (s.next_out.is_null() && s.avail_out != 0)
    {
        return STREAM_ERROR;
    }
    let Some(mut state) = s.state else {
        return STREAM_ERROR;
    };
    // SAFETY: init installed exclusive state, End clears the pointer.
    let state = unsafe { state.as_mut() };
    if state.status < 0 {
        return DATA_ERROR;
    }
    let initial = s.avail_in;
    loop {
        let draining = state.pending != 0;
        if !draining {
            let input = if s.avail_in == 0 {
                &[]
            } else if s.avail_in as usize > isize::MAX as usize {
                state.status = -3;
                s.adler = state.adler.into();
                return DATA_ERROR;
            } else {
                // SAFETY: nonempty SDK buffer, borrowed only for step.
                unsafe { slice::from_raw_parts(s.next_in, s.avail_in as usize) }
            };
            let (status, used, written) =
                state
                    .decoder
                    .step(input, true, &mut state.window, state.cursor, true);
            s.next_in = s.next_in.wrapping_add(used);
            s.avail_in -= used as u32;
            s.total_in = s.total_in.wrapping_add(used as c_ulong);
            state.status = status;
            state.pending = written;
            // A checksum mismatch includes these bytes. Other errors retain the prior Adler.
            if status >= 0 || status == -2 {
                state.adler = update_adler32(state.adler, &state.window[state.cursor..][..written]);
            }
            s.adler = state.adler.into();
        }

        let count = state.pending.min(s.avail_out as usize);
        if count != 0 {
            // SAFETY: decoder returns a contiguous run ending at or before
            // the window boundary. The SDK supplies at least count writable bytes.
            unsafe {
                ptr::copy_nonoverlapping(state.window.as_ptr().add(state.cursor), s.next_out, count)
            };
            s.next_out = s.next_out.wrapping_add(count);
            s.avail_out -= count as u32;
            s.total_out = s.total_out.wrapping_add(count as c_ulong);
            state.pending -= count;
            state.cursor = (state.cursor + count) % WINDOW;
        }
        match state.status {
            ..0 => return DATA_ERROR,
            0 if !draining && initial == 0 => return BUF_ERROR,
            1 if state.pending == 0 => return STREAM_END,
            _ => {}
        }
        if draining || s.avail_in == 0 || s.avail_out == 0 || state.pending != 0 {
            return OK;
        }
    }
}

/// # Safety
/// Null or an exclusive stream whose live state belongs to the installed free hook.
#[no_mangle]
pub unsafe extern "C" fn mz_inflateEnd(stream: Option<&mut Stream>) -> i32 {
    let Some(s) = stream else { return STREAM_ERROR };
    if let Some(state) = s.state {
        let Some(release) = s.zfree else {
            return STREAM_ERROR;
        };
        let opaque = s.opaque.map_or(ptr::null_mut(), NonNull::as_ptr);
        // SAFETY: init allocated one block without any nested owners.
        unsafe { release(opaque, state.as_ptr().cast()) };
        s.state = None;
    }
    OK
}
