//! The merged plane of a gray page against the full page: the same generation, the same bytes
//! read in the same order, the same picture and the same refusals, with half of the pixels held.
#![cfg(test)]
#![feature(optimize_attribute)]
#![allow(dead_code)]
#[path = "../../../rust/crates/xp-ffi/src/app"]
mod app {
    pub mod stable_owner;
}
#[path = "../../../rust/crates/xp-ffi/src/xtc_owner/mod.rs"]
mod xtc_owner;

use core::{cell::Cell, ffi::c_void, mem::MaybeUninit, ptr};
use std::alloc::{GlobalAlloc, Layout, System};
use xp_core::{
    book_io::xtc_reader::MEMORY_ERROR,
    glyph::{Clip, GlyphTarget},
    xtc::READ_ERROR,
};
use xtc_owner::{abi::*, resident::*, *};

/// Count the live bytes of one thread and refuse one request.
#[derive(Clone, Copy, Default)]
struct Heap {
    on: bool,
    requests: usize,
    refuse: usize,
    refused: bool,
    live: usize,
    peak: usize,
    largest: usize,
}
thread_local! { static HEAP: Cell<Heap> = const { Cell::new(Heap {
    on: false, requests: 0, refuse: 0, refused: false, live: 0, peak: 0, largest: 0,
}) }; }
struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut h = HEAP.get();
        if h.on {
            h.requests += 1;
            if h.requests == h.refuse {
                h.refused = true;
                HEAP.set(h);
                return ptr::null_mut();
            }
            h.live += layout.size();
            h.peak = h.peak.max(h.live);
            h.largest = h.largest.max(layout.size());
            HEAP.set(h);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, data: *mut u8, layout: Layout) {
        let mut h = HEAP.get();
        if h.on {
            h.live = h.live.wrapping_sub(layout.size());
            HEAP.set(h);
        }
        System.dealloc(data, layout)
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;
fn measured<T>(refuse: usize, work: impl FnOnce() -> T) -> (T, Heap) {
    HEAP.set(Heap {
        on: true,
        refuse,
        ..Default::default()
    });
    let result = work();
    let heap = HEAP.get();
    HEAP.set(Heap::default());
    (result, heap)
}

const PAGE: usize = 256;
const PIXELS: usize = PAGE + 22;
const SEED: u32 = 0x1234_5678;
struct File {
    data: Vec<u8>,
    at: usize,
    opened: bool,
    /// The end of the last read, and the bytes read without a gap since the last seek.
    from: usize,
    reads: usize,
}
unsafe fn file<'a>(p: *mut c_void) -> &'a mut File {
    &mut *p.cast()
}
unsafe extern "C" fn open(p: *mut c_void, _: *const u8) -> bool {
    file(p).at = 0;
    file(p).opened = true;
    true
}
unsafe extern "C" fn is_open(p: *mut c_void) -> bool {
    file(p).opened
}
unsafe extern "C" fn close(p: *mut c_void) {
    file(p).opened = false;
}
unsafe extern "C" fn read(p: *mut c_void, out: *mut u8, n: usize) -> i32 {
    let f = file(p);
    let count = n.min(f.data.len().saturating_sub(f.at));
    ptr::copy_nonoverlapping(f.data.as_ptr().add(f.at), out, count);
    f.at += count;
    f.reads += 1;
    count as i32
}
unsafe extern "C" fn seek(p: *mut c_void, at: u64) -> bool {
    file(p).at = at as usize;
    file(p).from = at as usize;
    true
}
unsafe extern "C" fn size(p: *mut c_void) -> u64 {
    file(p).data.len() as u64
}
unsafe extern "C" fn allocate(n: usize, kind: u32) -> *mut u8 {
    if kind == ALLOC_SHRINK {
        return ptr::null_mut();
    }
    assert!(kind != ALLOC_CHAPTERS);
    System.alloc(Layout::from_size_align(n, 8).unwrap())
}
unsafe extern "C" fn release(p: *mut u8, n: usize) {
    System.dealloc(p, Layout::from_size_align(n, 8).unwrap())
}
unsafe extern "C" fn diagnostic(_: *mut c_void, _: u32, _: u32, _: u32, _: u32, _: u32) {}
static LEAVES: XpXtcLeaves = XpXtcLeaves {
    open,
    is_open,
    close,
    read,
    seek,
    size,
    allocate,
    release,
    diagnostic,
};

/// One page of random planes. Each pair of plane bits occurs.
fn book(width: u16, height: u16, depth: u8) -> Vec<u8> {
    let (w, h) = (usize::from(width), usize::from(height));
    let size = if depth == 2 {
        w * h.div_ceil(8) * 2
    } else {
        w.div_ceil(8) * h
    };
    let mut b = vec![0; PIXELS];
    b[..4].copy_from_slice(if depth == 2 { b"XTCH" } else { b"XTC\0" });
    b[4] = 1;
    b[6] = 1;
    b[24..32].copy_from_slice(&128u64.to_le_bytes());
    b[32..40].copy_from_slice(&(PAGE as u64).to_le_bytes());
    b[128..136].copy_from_slice(&(PAGE as u64).to_le_bytes());
    b[136..140].copy_from_slice(&(size as u32 + 22).to_le_bytes());
    b[140..142].copy_from_slice(&width.to_le_bytes());
    b[142..144].copy_from_slice(&height.to_le_bytes());
    let page = &mut b[PAGE..];
    page[..4].copy_from_slice(if depth == 2 { b"XTH\0" } else { b"XTG\0" });
    page[4..6].copy_from_slice(&width.to_le_bytes());
    page[6..8].copy_from_slice(&height.to_le_bytes());
    page[10..14].copy_from_slice(&(size as u32).to_le_bytes());
    let mut seed = 17u32;
    b.extend((0..size).map(|_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    }));
    b
}

struct Book {
    owner: Box<MaybeUninit<XpXtcOwnerStorage>>,
    file: *mut File,
}
impl Book {
    fn new(data: Vec<u8>) -> Self {
        let mut owner = Box::new(MaybeUninit::uninit());
        let file = Box::into_raw(Box::new(File {
            data,
            at: 0,
            opened: false,
            from: 0,
            reads: 0,
        }));
        unsafe {
            xp_xtc_owner_init(owner.as_mut_ptr(), file.cast(), &LEAVES);
            assert_eq!(
                xp_xtc_owner_open(owner.as_mut_ptr(), b"a.xtc".as_ptr(), 5),
                0
            );
        }
        Self { owner, file }
    }
    fn file(&mut self) -> &mut File {
        unsafe { &mut *self.file }
    }
    fn error(&mut self) -> i32 {
        let mut view = MaybeUninit::uninit();
        unsafe {
            xp_xtc_owner_view(self.owner.as_mut_ptr(), false, view.as_mut_ptr());
            (*view.assume_init().state).error.get()
        }
    }
    /// The page, its generation and the heap that the load used.
    fn load(&mut self, merged: bool, refuse: usize) -> (Option<Page>, u32, Heap) {
        let mut generation = SEED;
        let owner = self.owner.as_mut_ptr();
        let (page, heap) = measured(refuse, || unsafe {
            xp_xtc_resident_load(owner, 0, &mut generation, merged)
        });
        ((!page.is_null()).then(|| Page(page)), generation, heap)
    }
}
impl Drop for Book {
    fn drop(&mut self) {
        unsafe {
            xp_xtc_owner_drop(self.owner.as_mut_ptr());
            drop(Box::from_raw(self.file));
        }
    }
}
struct Page(*mut Resident);
impl Drop for Page {
    fn drop(&mut self) {
        unsafe { xp_xtc_resident_drop(self.0) }
    }
}
impl Page {
    /// The whole panel in bands of 80 rows, as the panel, a toast and sleep read it.
    fn paint(&self, panel: [i32; 2], orientation: u8, pass: u8) -> Option<Vec<u8>> {
        let [width, height] = panel;
        let stride = (width + 7) / 8;
        let mut frame = vec![if pass == 0 { 255 } else { 0 }; (stride * height) as usize];
        let (right, bottom) = if orientation & 1 == 0 {
            (height, width)
        } else {
            (width, height)
        };
        for y in (0..height).step_by(80) {
            let rows = 80.min(height - y);
            let band = &mut frame[(y * stride) as usize..((y + rows) * stride) as usize];
            let target = GlyphTarget {
                buffer: band.as_mut_ptr(),
                buffer_len: band.len() as u32,
                width,
                height,
                stride,
                origin_y: y,
                rows,
                clip: Clip {
                    left: 0,
                    top: 0,
                    right,
                    bottom,
                },
                orientation,
                plane: 0,
                absolute: 0,
                strip: 1,
                scanning: 0,
            };
            if !unsafe { xp_xtc_resident_paint(&*self.0, &target, pass) } {
                return None;
            }
        }
        Some(frame)
    }
}
fn reference(data: &[u8], width: u16, height: u16, depth: u8) -> u32 {
    let mut digest = SEED;
    for byte in [width.to_le_bytes(), height.to_le_bytes()]
        .iter()
        .flatten()
        .chain(&[depth])
        .chain(&data[PIXELS..])
    {
        digest = (digest ^ u32::from(*byte)).wrapping_mul(16_777_619);
    }
    digest
}

/// The X3 and X4 pages, odd sizes, sizes next to a chunk and a piece, and a source larger than
/// a panel, which stays in one block.
const SIZES: [[u16; 2]; 9] = [
    [480, 800],
    [528, 792],
    [800, 480],
    [13, 21],
    [1, 1],
    [64, 1024],
    [128, 65],
    [257, 511],
    [800, 1200],
];

#[test]
fn a_merged_page_has_the_generation_and_the_picture_of_the_full_page() {
    for [width, height] in SIZES {
        let data = book(width, height, 2);
        let size = data.len() - PIXELS;
        let expected = reference(&data, width, height, 2);
        let mut b = Book::new(data);
        let (full, generation, before) = b.load(false, 0);
        let ends = (b.file().from, b.file().at);
        assert_eq!(generation, expected, "{width}x{height}");
        let (merged, generation, after) = b.load(true, 0);
        assert_eq!(generation, expected, "{width}x{height}");
        // Every read continues the one before it, so equal ends are equal bytes in equal order.
        assert_eq!((b.file().from, b.file().at), ends);
        assert_eq!(ends, (PAGE, PIXELS + size));
        let (full, merged) = (full.unwrap(), merged.unwrap());
        for panel in [[792, 528], [800, 480]] {
            for orientation in 0..4 {
                assert!(
                    full.paint(panel, orientation, 0).unwrap()
                        == merged.paint(panel, orientation, 0).unwrap(),
                    "{width}x{height} on {panel:?}, orientation {orientation}"
                );
                for pass in [1, 2] {
                    assert!(full.paint(panel, orientation, pass).is_some());
                    assert!(merged.paint(panel, orientation, pass).is_none());
                }
            }
        }
        // One plane is gone. The piece is at most 1,024 B and does not outlive the load.
        assert!(after.live <= before.live - size / 2, "{width}x{height}");
        assert!(after.peak <= after.live + 1024, "{width}x{height}");
        assert!(after.largest <= before.largest.max(1024));
    }
}

#[test]
fn a_mono_page_ignores_the_request() {
    let data = book(480, 800, 1);
    let expected = reference(&data, 480, 800, 1);
    let mut b = Book::new(data);
    b.load(false, 0);
    b.file().reads = 0;
    let (full, first, before) = b.load(false, 0);
    let reads = b.file().reads;
    let (same, second, after) = b.load(true, 0);
    assert_eq!((first, second), (expected, expected));
    assert_eq!(b.file().reads, 2 * reads);
    assert_eq!((before.requests, before.peak), (after.requests, after.peak));
    let (full, same) = (full.unwrap(), same.unwrap());
    for pass in 0..3 {
        assert!(full.paint([800, 480], 0, pass) == same.paint([800, 480], 0, pass));
    }
}

#[test]
fn a_changed_bit_that_the_merge_hides_changes_the_generation() {
    let data = book(480, 800, 2);
    let plane = (data.len() - PIXELS) / 2;
    let hidden = (0..plane)
        .find(|&i| data[PIXELS + i] & !data[PIXELS + plane + i] & 1 != 0)
        .unwrap();
    let mut b = Book::new(data);
    let (first, before, _) = b.load(true, 0);
    b.file().data[PIXELS + plane + hidden] ^= 1;
    let (second, after, _) = b.load(true, 0);
    assert!(first.unwrap().paint([800, 480], 0, 0) == second.unwrap().paint([800, 480], 0, 0));
    assert_ne!(before, after);
    assert_eq!(after, b.load(false, 0).1);
}

#[test]
fn each_refused_request_and_each_short_file_refuses_the_page() {
    for merged in [false, true] {
        let mut b = Book::new(book(528, 792, 2));
        let requests = b.load(merged, 0).2.requests;
        for refuse in 1..=requests {
            let (page, generation, heap) = b.load(merged, refuse);
            assert!(heap.refused && page.is_none() && heap.live == 0);
            // The last request is the owner. The bytes were complete before it.
            assert!(generation == SEED || refuse == requests, "request {refuse}");
            assert_eq!(b.error(), MEMORY_ERROR, "request {refuse}");
        }
        assert!(b.load(merged, 0).0.is_some());

        let whole = b.file().data.len();
        for left in [
            PIXELS,
            PIXELS + 9000,
            whole - 52272,
            whole - 1025,
            whole - 1,
        ] {
            b.file().data.truncate(whole);
            b.file().data.resize(whole, 0);
            b.file().data.truncate(left);
            let (page, generation, heap) = b.load(merged, 0);
            assert!(page.is_none() && heap.live == 0);
            assert_eq!((generation, b.error()), (SEED, READ_ERROR), "{left} bytes");
        }
    }
}
