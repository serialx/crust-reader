// SAFETY(unsafe_code): Both frozen and live viewer fixtures borrow a terminated path and bounded buffers from the native driver only for synchronous calls.
// No product archive. The modules below are generated in the build directory.
#![allow(dead_code)]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_char, c_void, CStr};
mod cover;
mod pixels;
include!("diagnostic.rs");
use cover::{Cover, Error, Output};
use images::{ViewerOutput, ViewerSize as Size};

#[repr(C)]
struct ScreenSize {
    width: i32,
    height: i32,
}

unsafe extern "C" {
    safe fn geometry() -> ScreenSize;
    safe fn mode() -> u8;
    safe fn crop() -> u8;
    safe fn set_mode(value: u8);
    safe fn bad(id: i32) -> bool;
    safe fn resident() -> bool;
    safe fn event(op: *const c_char, a: i32, b: i32);
    safe fn failed(op: *const c_char, n: usize) -> bool;
    fn cache_name(index: usize, buffer: *mut u8, len: usize) -> bool;
    fn invalidate(path: *const u8, len: usize);
    fn remove_file(path: *const u8);
    fn pxc_open(path: *const u8) -> bool;
    fn pxc_write(bytes: *const u8, len: usize) -> bool;
    safe fn pxc_close() -> bool;
    safe fn pxc_abort();
    fn dimensions(w: *mut u16, h: *mut u16);
    fn decode_start(path: *const u8, size: &Size, no_buffer: bool);
    safe fn save_settings() -> bool;
}

macro_rules! note {
    ($name:literal, $a:expr, $b:expr) => {
        event(concat!($name, "\0").as_ptr().cast(), $a as i32, $b as i32)
    };
}

struct Alloc;
// SAFETY: successful requests and their deallocations use System unchanged.
// These callbacks log through C++ without allocating Rust memory.
unsafe impl GlobalAlloc for Alloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if failed(c"rust.alloc".as_ptr(), layout.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: forwarding the allocator's original layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note!("rust.free", layout.size(), 0);
        // SAFETY: all non-null addresses came from System.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOC: Alloc = Alloc;

mod direct {
    use super::images::{Glyphs, Target};
    pub unsafe fn xp_native_render_target(out: *mut Target) {
        // SAFETY: viewer provides one uninitialized target. The probe tests
        // buffer presence only and never follows the synthetic frame pointer.
        unsafe {
            out.write(Target {
                glyphs: Glyphs {
                    buffer: std::ptr::NonNull::dangling().as_ptr(),
                    buffer_len: 1,
                    rows: 1,
                },
            })
        };
    }
}

mod images {
    use super::*;
    use pixels::{ByteSink, PixelCacheWriter};
    use std::{marker::PhantomPinned, mem::MaybeUninit, pin::Pin, ptr};
    include!("images.rs");

    pub(super) struct Glyphs {
        pub(super) buffer: *mut u8,
        pub(super) buffer_len: usize,
        pub(super) rows: u16,
    }
    pub(super) struct Target {
        pub(super) glyphs: Glyphs,
    }
    struct FileStorage {
        words: [MaybeUninit<usize>; if size_of::<usize>() == 4 { 3 } else { 8 }],
    }
    struct File {
        storage: FileStorage,
        pinned: PhantomPinned,
    }
    enum FileOp {
        Init,
    }
    struct Image {
        path: *const u8,
        source: *const u8,
        path_len: usize,
        source_len: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }
    struct Physical<'a> {
        target: Option<&'a mut Target>,
        image: Image,
        file: Pin<&'a mut File>,
        cache: *const u8,
        initialized: bool,
        shortage: bool,
        retry_shortage: bool,
        dither_images: bool,
        write_cache: bool,
    }
    impl Physical<'_> {
        fn scalar(&self, _: FileOp, _: u32) {}
    }

    mod decode {
        use super::*;
        #[derive(Clone, Copy, PartialEq)]
        pub enum Format {
            Jpeg,
        }
        pub fn format(_: &[u8]) -> Option<Format> {
            Some(Format::Jpeg)
        }
        pub struct Readback {
            pub context: *mut c_void,
            pub write: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> bool,
            pub read: Option<()>,
            pub size: usize,
        }
        pub struct Decode<'a, 'b> {
            pub physical: &'a mut Physical<'b>,
            pub viewer: bool,
            pub readback: Option<&'a Readback>,
            pub written: bool,
        }
        impl<'a, 'b> Decode<'a, 'b> {
            pub fn new(physical: &'a mut Physical<'b>, _: Pin<&mut File>, _: Format) -> Self {
                Self {
                    physical,
                    viewer: false,
                    readback: None,
                    written: false,
                }
            }
            pub fn config(&self) -> Size {
                let i = &self.physical.image;
                Size {
                    x: i.x,
                    y: i.y,
                    width: i.width,
                    height: i.height,
                    ..Size::default()
                }
            }
        }
        pub fn probe_context(d: &mut Decode, _: Format, w: &mut u16, h: &mut u16) -> bool {
            // SAFETY: two separate initialized dimensions, borrowed synchronously.
            unsafe { dimensions(w, h) };
            d.physical.shortage = failed(c"probe.memory".as_ptr(), 0);
            !d.physical.shortage && !failed(c"probe.io".as_ptr(), 0)
        }
        pub fn render_bitmap(_: &mut Decode, _: Format, _: Option<()>) -> bool {
            unreachable!()
        }
    }

    impl ByteSink for decode::Decode<'_, '_> {
        fn image_diagnostic(&mut self, kind: Diagnostic, a: u32, _: u32, _: u32, _: u32) {
            if matches!(kind, Diagnostic::CacheAllocation) {
                self.physical.shortage = true;
            }
            note!("pixel.diagnostic", kind, a);
        }
        fn open(&mut self) -> bool {
            // SAFETY: the caller keeps the terminated destination alive.
            unsafe { pxc_open(self.physical.cache) }
        }
        fn write(&mut self, data: &[u8]) -> bool {
            // SAFETY: no bytes outlive this synchronous write.
            unsafe { pxc_write(data.as_ptr(), data.len()) }
        }
        fn close(&mut self) -> bool {
            pxc_close()
        }
        fn abort(&mut self) {
            pxc_abort()
        }
    }
    mod jpeg {
        use super::*;
        // Inject levels at the decoded pixel boundary, above the real cache writer.
        pub fn render(d: &mut decode::Decode, size: Size) -> bool {
            let no_buffer = d.physical.target.as_ref().unwrap().glyphs.buffer.is_null();
            // SAFETY: the synthetic C string and placement live through the call.
            unsafe { decode_start(d.physical.image.path, &size, no_buffer) };
            d.physical.shortage = failed(c"decode.memory".as_ptr(), 0);
            if d.physical.shortage || failed(c"decode.io".as_ptr(), 0) {
                return false;
            }
            let mut pixels = PixelCacheWriter::default();
            if pixels.begin(d, size.width, size.height, 1) {
                for y in 0..size.height {
                    if !pixels.advance(d, y) {
                        break;
                    }
                    for x in 0..size.width {
                        pixels.pixel(x, y, ((x + 3 * y) % 4) as u8);
                    }
                }
                // Decoder completion alone does not imply the cache was written.
                d.written = pixels.finish(d);
            }
            true
        }
    }
}

// The card directory contains matches and lookalikes. Run the real filter.
mod cache {
    use super::*;
    struct Card<const N: usize>;
    struct Dir {
        next: Cell<usize>,
        open: bool,
    }
    struct Entry {
        name: [u8; 51],
        valid: bool,
    }
    impl<const N: usize> Card<N> {
        fn new() -> Self {
            Self
        }
        fn open(&self, path: &CStr) -> Dir {
            assert_eq!(path, c"/.crosspoint");
            Dir {
                next: Cell::new(0),
                open: !failed(c"cache.open".as_ptr(), 0),
            }
        }
        fn remove(&self, name: &[u8]) {
            let name = CStr::from_bytes_until_nul(name).unwrap();
            // SAFETY: the bounded path includes its terminator.
            unsafe { remove_file(name.as_ptr().cast()) }
        }
    }
    impl Dir {
        fn directory(&self) -> bool {
            self.open
        }
        fn next(&self) -> Entry {
            let n = self.next.get();
            self.next.set(n + 1);
            let mut name = [0; 51];
            // SAFETY: writable array spans the advertised length.
            let valid = unsafe { cache_name(n, name.as_mut_ptr(), name.len()) };
            Entry { name, valid }
        }
    }
    impl Entry {
        fn valid(&self) -> bool {
            self.valid
        }
        fn name(&self, name: &mut [u8]) {
            name.copy_from_slice(&self.name);
        }
        fn close(&mut self) {
            note!("cache.close", 0, 0);
        }
    }
    include!("invalidate.rs");
}
#[derive(Default)]
struct Card;
impl Card {
    fn sleep_image_changed(&self, path: &[u8]) {
        // SAFETY: path is read only for the given length.
        unsafe { invalidate(path.as_ptr(), path.len()) };
        cache::sleep_image_changed(path)
    }
}
mod settings {
    pub mod save {
        pub fn save() -> bool {
            super::super::save_settings()
        }
    }
}
type Reader = u8;
include!("writer.rs");

impl Cover {
    // Observe the typed result before the buffered caller reduces it to a bool.
    fn write(self, path: &[u8], bands: bool, out: &mut impl Output) -> Result<()> {
        let r = self.write_inner(path, bands, out);
        note!(
            "result",
            match r {
                Ok(()) => 0,
                Err(Error::Io) => 1,
                Err(Error::Shortage) => 2,
            },
            bands
        );
        r
    }
}

enum Kind {
    Clear,
}
enum Query {
    AbsoluteSupported,
}
enum Refresh {
    Fast,
}
struct App {
    epub: Epub,
    resources: Resources,
    runtime: Runtime,
}
struct Epub;
struct Resources;
struct Runtime {
    delay_ms: unsafe fn(u32),
}
struct Guard;
fn app() -> &'static App {
    static APP: App = App {
        epub: Epub,
        resources: Resources,
        runtime: Runtime {
            delay_ms: |ms| note!("delay", ms, 0),
        },
    };
    &APP
}
impl Epub {
    fn query(&self, _: Query) -> u8 {
        1
    }
}
impl App {
    fn render_lock(&self) -> Guard {
        note!("lock", 0, 0);
        Guard
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        note!("unlock", 0, 0);
    }
}
fn operation(_: Kind, mode: u8, value: u32) {
    note!("clear", mode, value);
}
fn release() {
    note!("release", 0, 0);
}
fn refresh(_: Refresh) {
    note!("refresh", 0, 0);
}
fn transfer(_: Option<()>) -> bool {
    !failed(c"transfer".as_ptr(), 0)
}
fn confirmation(_: &[u8], selection: u8) -> Option<Frame> {
    (!failed(c"confirmation".as_ptr(), selection as usize)).then_some(Frame)
}
struct Frame;
impl Frame {
    unsafe fn show(&self) -> bool {
        !failed(c"restore".as_ptr(), 0)
    }
}
#[derive(Clone, Copy)]
enum Base {
    Confirmation,
    White,
    Cover,
}
#[derive(Default)]
struct Rect {
    _pad: u8,
}
#[derive(Default)]
struct Popup {
    _pad: u8,
}
struct Underlay {
    base: Base,
    popups: [Popup; 1],
}
impl Underlay {
    fn new(_: &[u8], base: Base, selection: u8) -> Self {
        note!("underlay", base, selection);
        Self {
            base,
            popups: [Popup::default()],
        }
    }
    fn popup(&mut self, id: u8, _: &mut Rect, _: u8) -> bool {
        !failed(c"popup".as_ptr(), id.into())
    }
}
const STR_LOADING_POPUP: u8 = 1;
const STR_DONE: u8 = 2;
const STR_FAILED_LOWER: u8 = 3;
struct Text {
    data: u8,
}
fn tr(data: u8) -> Text {
    Text { data }
}
impl Resources {
    unsafe fn popup_draw(&self, t: Text) {
        note!("popup.buffer", t.data, 0);
    }
}
struct Name<'a>(&'a CStr);
impl<'a> Name<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.0.to_bytes()
    }
    fn wire(&self) -> Wire<'a> {
        Wire(self.bytes())
    }
}
struct Wire<'a>(&'a [u8]);
impl<'a> Wire<'a> {
    unsafe fn bytes(&self) -> Option<&'a [u8]> {
        Some(self.0)
    }
}
struct Model {
    retry: Retry,
}
struct Retry {
    cover: u8,
}
struct Visit<'a> {
    path: Name<'a>,
    model: Model,
}
impl Visit<'_> {
    fn enter(&mut self, _: &&Card, overlay: bool) {
        note!("reenter", overlay, 0);
    }
}
#[derive(Default)]
struct Record {
    selection: u8,
    loading: bool,
}
struct Screen<'a> {
    visit: UnsafeCell<Visit<'a>>,
    record: UnsafeCell<Record>,
}
impl Screen<'_> {
    fn publish(&self, v: &Visit, base: Base) {
        note!("publish", base, v.model.retry.cover);
    }
    fn log(&self, _: &[u8]) {
        note!("log", 0, 0);
    }
    fn paint(&self, _: &Visit, out: Option<&mut Underlay>) {
        note!("paint", out.unwrap().base, 0);
    }
    fn show(&self, _: &Visit) {
        note!("show", 0, 0);
    }
}
include!("save.rs");

#[no_mangle]
unsafe extern "C" fn run_viewer(name: *const c_char, selection: u8, cover: bool, size: &mut Size) {
    // SAFETY: C++ owns the terminated path until this call returns.
    let path = Name(unsafe { CStr::from_ptr(name) });
    if path.bytes() == b"fit" {
        *size = probe(b"/image.jpg\0", cover).unwrap();
        return;
    }
    let screen = Screen {
        visit: UnsafeCell::new(Visit {
            path,
            model: Model {
                retry: Retry { cover: 0 },
            },
        }),
        record: UnsafeCell::new(Record::default()),
    };
    screen.save(selection);
    let v = screen.visit.into_inner();
    let r = screen.record.into_inner();
    note!("retry", v.model.retry.cover, r.loading);
}
