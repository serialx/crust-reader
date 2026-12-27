// SAFETY(unsafe_code): The host observer delegates to System with the original layouts.
// All input, page and band loans end before the owner drops.
//! Host only. Drive the product overlay, including its original decoder and
//! both panel passes. Each invocation of the probe runs a single case.
#![allow(dead_code, unused_imports)]
#[path = "../../rust/crates/xp-ffi/src/app/sleep_art/mod.rs"]
mod art;
#[path = "../../rust/crates/xp-ffi/src/image.rs"]
mod image;
#[path = "../../rust/crates/xp-ffi/src/png.rs"]
mod png;
use art::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    fs,
    sync::atomic::{AtomicUsize as A, Ordering::Relaxed},
};
use xp_core::image::frame::Target;
// Record successful frees as negative lengths without allocating from
// inside the allocator. Refuse the requested number of windows, or a
// workspace only. Mode 11 refuses the first window and the replacement block. Observation starts after the test buffers are ready.
const WORKSPACE: usize = if usize::BITS == 64 { 6800 } else { 6792 };
struct Watch;
#[global_allocator]
static G: Watch = Watch;
static N: A = A::new(0);
static STOP: A = A::new(0);
static LOG: [A; 256] = [const { A::new(0) }; 256];
fn record(n: usize) -> bool {
    let k = N.load(Relaxed);
    if k == 0 {
        return false;
    }
    if k >= LOG.len() {
        return false;
    }
    N.store(k + 1, Relaxed);
    LOG[k].store(n, Relaxed);
    if STOP.load(Relaxed) == 11 {
        if n == 32768 {
            STOP.store(12, Relaxed);
            return true;
        }
    } else if STOP.load(Relaxed) == 12 && n == 8184 {
        return true;
    }
    n == 32768
        && STOP.load(Relaxed) < 10
        && STOP.load(Relaxed) > 0
        && STOP.fetch_sub(1, Relaxed) > 0
        || n == WORKSPACE && STOP.load(Relaxed) == 10
}
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if record(l.size()) {
            return std::ptr::null_mut();
        }
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if record(l.size()) {
            return std::ptr::null_mut();
        }
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        record(0usize.wrapping_sub(l.size()));
        System.dealloc(p, l)
    }
}
#[derive(Default)]
struct Heap(Reason);
impl Scratch for Heap {
    fn admit(&mut self, _: usize) -> Paint {
        Ok(())
    }
    fn because(&mut self, r: Reason) {
        self.0 = r
    }
}
struct PngIo {
    bytes: Vec<u8>,
    events: Vec<(u32, usize)>,
}

impl PngIo {
    fn services(&mut self) -> png::Callbacks {
        use std::ffi::c_void;
        unsafe extern "C" fn read(
            raw: *mut c_void,
            offset: u32,
            dest: *mut u8,
            len: usize,
        ) -> usize {
            let io = unsafe { &mut *raw.cast::<PngIo>() };
            io.events.push((offset, len));
            let Some(data) = io.bytes.get(offset as usize..) else {
                return 0;
            };
            let count = len.min(data.len());
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), dest, count) };
            count
        }
        unsafe extern "C" fn write(_: *mut c_void, _: u32, _: *const u8, _: usize) -> bool {
            false
        }
        unsafe extern "C" fn progress(raw: *mut c_void) {
            unsafe { (*raw.cast::<PngIo>()).events.push((u32::MAX, 0)) };
        }
        unsafe extern "C" fn diagnostic(
            raw: *mut c_void,
            event: u32,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
        ) {
            unsafe {
                (*raw.cast::<PngIo>())
                    .events
                    .push((u32::MAX - 1, event as usize))
            };
        }
        png::Callbacks {
            context: std::ptr::from_mut(self).cast(),
            read,
            target: None,
            write,
            progress,
            size: self.bytes.len() as u32,
            diagnostic: Some(diagnostic),
        }
    }
}

fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let bytes = fs::read(&args[1]).unwrap();
    let background = fs::read(&args[2]).unwrap();
    let fail = args[3].parse().unwrap();
    // Optional physical-plane oracle. Input is packed in panel order.
    let physical = args.len() > 4;
    let (width, height, orientation, crop) = if physical {
        (
            args[4].parse::<usize>().unwrap(),
            args[5].parse::<usize>().unwrap(),
            args[6].parse::<u8>().unwrap(),
            args[7] == "crop",
        )
    } else {
        (792, 528, 0, false)
    };
    let stride = width / 8;
    let (w, h) = if orientation & 1 == 0 {
        (height, width)
    } else {
        (width, height)
    };
    let (source_w, source_h) = if physical {
        (
            i32::from_be_bytes(bytes[16..20].try_into().unwrap()),
            i32::from_be_bytes(bytes[20..24].try_into().unwrap()),
        )
    } else {
        (528, 792)
    };
    let mut io = PngIo {
        bytes,
        events: Vec::with_capacity(4096),
    };
    let screen = Screen {
        width: w as i32,
        height: h as i32,
        crop,
        filter: Filter::None,
    };
    let mut heap = Heap::default();
    let png = Png::new(screen, source_w, source_h).unwrap();
    let mut result = vec![0u8; width * height];
    let mut band = vec![255u8; stride * 80];
    if !physical {
        N.store(1, Relaxed);
    }
    let mut page = Frame::page(screen, &mut heap).unwrap();
    for first in (0..height).step_by(80) {
        let n = 80.min(height - first);
        if physical {
            page.background(
                orientation,
                first as i32,
                stride,
                &background[first * stride..(first + n) * stride],
                false,
            );
            continue;
        }
        band.fill(0);
        for y in first..first + n {
            for x in 0..792 {
                if background[x * 528 + 527 - y] == 239 {
                    band[(y - first) * 99 + x / 8] |= 128 >> (x % 8)
                }
            }
        }
        page.background(0, first as i32, 99, &band[..n * 99], false);
    }
    STOP.store(fail, Relaxed);
    let ok =
        unsafe { png.decode(&io.services(), Destination::Dense(&mut page), &mut heap) }.is_ok();
    if ok {
        let modes = if physical {
            &[(0, false), (1, true), (2, true), (1, false), (2, false)][..]
        } else {
            &[(1, true), (2, true)][..]
        };
        for (index, &(mode, absolute)) in modes.iter().enumerate() {
            for first in (0..height).step_by(80).rev() {
                let n = 80.min(height - first);
                let target = Target {
                    data: band.as_mut_ptr(),
                    len: n * stride,
                    stride: stride as i32,
                    origin: first as i32,
                    rows: n as i32,
                    width: width as i32,
                    height: height as i32,
                    mode,
                    orientation,
                    absolute: absolute.into(),
                };
                unsafe { page.paint(target, None, false, absolute) }.unwrap();
                if physical {
                    let start = (height * index + first) * stride;
                    result[start..start + n * stride].copy_from_slice(&band[..n * stride]);
                    continue;
                }
                for y in first..first + n {
                    for x in 0..792 {
                        result[x * 528 + 527 - y] |=
                            ((band[(y - first) * 99 + x / 8] >> (7 - x % 8)) & 1) << (mode - 1);
                    }
                }
            }
        }
    }
    if physical {
        assert!(ok, "dense decode failed");
        fs::write("dense.raw", &result[..5 * height * stride]).unwrap();
        return;
    }
    drop(page);
    let len = N.swap(0, Relaxed);
    assert!(len < LOG.len());
    let log = LOG[1..len]
        .iter()
        .map(|e| e.load(Relaxed) as isize)
        .collect::<Vec<_>>();
    println!("{ok} {:?} {:?}", heap.0, log);
    for p in &mut result {
        *p = [16, 81, 157, 239][*p as usize]
    }
    fs::write("result.raw", result).unwrap();
    fs::write("events", format!("{:?}", io.events)).unwrap();
}
