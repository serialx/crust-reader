//! File and codec loans end before the source file is released. The existing
//! EPUB file leaves own the same HAL handles used by the bitmap decoder.
use super::super::alloc::vec::Vec;
use super::*;
use app::{
    abi,
    epub::{abi::XpEpubLeaves, book_owner::sleep as book},
    resources::Text,
};
use art::{
    files::{self, Cycle, Files},
    Bitmap, Input, Paint, Picture, Refused, Storage,
};
use core::{
    ffi::CStr,
    mem::MaybeUninit,
    ptr::{self, NonNull},
};

extern "C" {
    fn xp_native_sleep_directory(path: *const u8) -> Raw;
    fn xp_native_sleep_next(dir: Raw) -> Raw;
    fn xp_native_sleep_is_directory(file: Raw) -> bool;
    fn xp_native_sleep_name(file: Raw, name: *mut u8, size: usize);
    fn xp_native_sleep_skip(file: Raw, bytes: u32);
    fn xp_native_sleep_byte(file: Raw) -> i32;
    fn xp_native_sleep_modified(file: Raw) -> u32;
    fn xp_native_sleep_random(bound: u32) -> u32;
    fn xp_native_sleep_cycle(overlay: bool) -> *mut Cycle;
    fn xp_native_sleep_gray_tag() -> *const core::ffi::c_char;
    fn xp_native_sleep_bitmap(
        file: Raw,
        dither: bool,
        thresholds: bool,
        h: *mut art::Header,
        native: *mut bool,
    ) -> Raw;
    fn xp_native_sleep_bitmap_drop(bitmap: Raw);
    fn xp_native_sleep_complete(bitmap: Raw) -> bool;
    fn xp_native_sleep_seek_row(bitmap: Raw, row: i32) -> bool;
    fn xp_native_sleep_read_row(bitmap: Raw, dest: *mut u8, scratch: *mut u8) -> bool;
    fn xp_native_sleep_convert(file: Raw, out: Raw, crop: bool, original: bool) -> bool;
    fn xp_native_sleep_codec(path: *const u8, cache: *const u8) -> Raw;
    fn xp_native_sleep_codec_drop(codec: Raw);
    fn xp_native_sleep_png(file: Raw, out: *mut crate::png::Services) -> Raw;
    fn xp_native_sleep_png_drop(png: Raw, file: Raw);
}

fn text(path: &CStr) -> abi::Text {
    abi::Text::from_terminated(path.to_bytes_with_nul())
}
pub(super) struct File {
    leaves: &'static XpEpubLeaves,
    raw: Raw,
    pub(super) bitmap: Raw,
    png: Raw,
    header: art::Header,
}
impl File {
    fn new(leaves: &'static XpEpubLeaves, raw: Raw) -> Option<Self> {
        (!raw.is_null()).then_some(raw).map(|raw| Self {
            leaves,
            raw,
            bitmap: ptr::null_mut(),
            png: ptr::null_mut(),
            header: Default::default(),
        })
    }
    fn finish(&mut self) -> bool {
        self.release_probe();
        unsafe {
            if !self.png.is_null() {
                xp_native_sleep_png_drop(self.png, self.raw);
                self.png = ptr::null_mut()
            }
            !self.raw.is_null()
                && (self.leaves.file_close)(core::mem::replace(&mut self.raw, ptr::null_mut())) != 0
        }
    }
}
impl Drop for File {
    fn drop(&mut self) {
        self.finish();
    }
}
impl sleep::FrameFile for File {
    fn write(&mut self, data: &[u8]) -> usize {
        unsafe { (self.leaves.file_write)(self.raw, data.as_ptr(), data.len() as u32) as usize }
    }
    fn close(mut self) -> bool {
        self.finish()
    }
}
impl files::File for File {
    fn is_directory(&self) -> bool {
        unsafe { xp_native_sleep_is_directory(self.raw) }
    }
    fn next(&mut self) -> Option<Self> {
        Self::new(self.leaves, unsafe { xp_native_sleep_next(self.raw) })
    }
    fn get_name(&self, name: &mut [u8]) {
        unsafe { xp_native_sleep_name(self.raw, name.as_mut_ptr(), name.len()) }
    }
    fn parse_bitmap(&mut self) -> bool {
        let ok = self.parse(art::Source::Ready).is_ok();
        self.release_probe();
        ok
    }
    fn seek_start(&mut self) -> bool {
        self.seek(0)
    }
    fn read(&mut self, data: &mut [u8]) -> usize {
        Input::read(self, data)
    }
}
impl Input for File {
    fn seek(&mut self, at: u32) -> bool {
        unsafe { (self.leaves.file_seek)(self.raw, at) != 0 }
    }
    fn skip(&mut self, bytes: u32) {
        unsafe { xp_native_sleep_skip(self.raw, bytes) }
    }
    fn byte(&mut self) -> Option<u8> {
        unsafe { xp_native_sleep_byte(self.raw) }.try_into().ok()
    }
    fn read(&mut self, dest: &mut [u8]) -> usize {
        unsafe { (self.leaves.file_read)(self.raw, dest.as_mut_ptr(), dest.len() as u32) }.max(0)
            as usize
    }
}
impl Picture for File {
    fn parse(&mut self, source: art::Source) -> Paint<bool> {
        self.release_probe();
        let mut native = false;
        self.bitmap = unsafe {
            xp_native_sleep_bitmap(
                self.raw,
                matches!(source, art::Source::Original { .. }),
                source == art::Source::Original { thresholds: true },
                &mut self.header,
                &mut native,
            )
        };
        (!self.bitmap.is_null()).then_some(native).ok_or(Refused)
    }
    fn complete(&self) -> bool {
        unsafe { xp_native_sleep_complete(self.bitmap) }
    }
    fn release_probe(&mut self) {
        if !self.bitmap.is_null() {
            unsafe { xp_native_sleep_bitmap_drop(self.bitmap) }
            self.bitmap = ptr::null_mut()
        }
    }
    fn identity(&self) -> (usize, u32) {
        unsafe {
            (
                (self.leaves.file_size)(self.raw) as usize,
                xp_native_sleep_modified(self.raw),
            )
        }
    }
}
impl Bitmap for File {
    fn header(&self) -> art::Header {
        self.header
    }
    fn seek_undithered(&mut self, row: i32) -> Paint {
        unsafe { xp_native_sleep_seek_row(self.bitmap, row) }
            .then_some(())
            .ok_or(Refused)
    }
    fn next(&mut self, packed: &mut [u8], scratch: &mut [u8]) -> Paint {
        if packed.len() < (self.header.width as usize).div_ceil(4)
            || scratch.len() < self.header.row_bytes
        {
            return Err(Refused);
        }
        unsafe { xp_native_sleep_read_row(self.bitmap, packed.as_mut_ptr(), scratch.as_mut_ptr()) }
            .then_some(())
            .ok_or(Refused)
    }
}
pub(super) struct Card<'a>(pub(super) &'a App);
impl Files for Card<'_> {
    type File = File;
    fn open(&self, path: &CStr) -> Option<File> {
        let leaves = self.0.epub;
        let raw = unsafe {
            match path.to_bytes() {
                b"/.sleep" | b"/sleep" | b"/.sleep-overlay" | b"/sleep-overlay" => {
                    xp_native_sleep_directory(path.as_ptr().cast())
                }
                name => (leaves.file_open_read)(
                    text(path),
                    text(if files::png(name) { c"PNG" } else { c"SLP" }),
                ),
            }
        };
        File::new(leaves, raw)
    }
    fn scratch(&self, n: usize) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        data.try_reserve_exact(n).ok()?;
        data.resize(n, 0);
        Some(data)
    }
    fn random(&self, upper: u32) -> u32 {
        unsafe { xp_native_sleep_random(upper) }
    }
    fn cycle(&self, kind: files::Kind) -> Cycle {
        unsafe { *xp_native_sleep_cycle(kind == files::Kind::Overlay) }
    }
    fn save(&self, kind: files::Kind, cycle: Cycle) {
        unsafe { *xp_native_sleep_cycle(kind == files::Kind::Overlay) = cycle }
        crate::settings::save::save_sleep_state();
    }
    fn delay_ms(&self, ms: u32) {
        unsafe { (self.0.runtime.delay_ms)(ms) }
    }
}
unsafe impl Storage for Card<'_> {
    type Output = File;
    fn exists(&self, path: &CStr) -> bool {
        unsafe { (self.0.resources.path_exists)(text(path)) != 0 }
    }
    fn hash(&self, bytes: &[u8]) -> u64 {
        unsafe { (self.0.epub.native_path_hash)(abi::Text::from_bytes(bytes)) }
    }
    fn gray_tag(&self) -> &str {
        unsafe { CStr::from_ptr(xp_native_sleep_gray_tag()) }
            .to_str()
            .unwrap_or_default()
    }
    fn create(&self, path: &CStr) -> Option<File> {
        File::new(self.0.epub, unsafe {
            (self.0.epub.file_open_write)(text(path), text(c"SLP"))
        })
    }
    fn convert(&self, file: &mut File, out: &mut File, crop: bool, original: bool) -> bool {
        unsafe { xp_native_sleep_convert(file.raw, out.raw, crop, original) }
    }
    fn close(&self, mut file: File) -> bool {
        file.finish()
    }
    fn rename(&self, from: &CStr, to: &CStr) -> bool {
        unsafe { (self.0.epub.path_rename)(text(from), text(to)) != 0 }
    }
    fn remove(&self, path: &CStr) {
        unsafe { (self.0.epub.path_remove)(text(path)) };
    }
    fn png(&self, file: &mut File) -> Paint<crate::png::Services> {
        if !file.png.is_null() {
            return Err(Refused);
        }
        let mut io = MaybeUninit::uninit();
        unsafe {
            file.png = xp_native_sleep_png(file.raw, io.as_mut_ptr());
            if file.png.is_null() {
                return Err(Refused);
            }
            let services = io.assume_init();
            // The resident decoder writes only via the packed row loan.
            // The framebuffer decoder needs its original pixel target.
            #[cfg(feature = "display-uc8253")]
            let services = crate::png::Services {
                target: None,
                ..services
            };
            Ok(services)
        }
    }
}

struct Codec(NonNull<c_void>);
unsafe impl book::Codec for Codec {
    fn object(&mut self) -> NonNull<c_void> {
        self.0
    }
}
impl Drop for Codec {
    fn drop(&mut self) {
        unsafe { xp_native_sleep_codec_drop(self.0.as_ptr()) }
    }
}

#[inline(never)]
pub(super) fn lookup(app: &App, screen: art::Screen, panel: &art::Panel) -> Option<Text> {
    let path = Text::copy(unsafe { (app.epub.state_open_path)().bytes()? }).ok()?;
    if path.is_empty() {
        return None;
    }
    let cover = book::SleepCover {
        cropped: screen.crop,
        original: screen.original(panel.direct || panel.absolute),
        generated: false,
    };
    book::lookup(
        app.resources,
        app.epub,
        app.runtime.now_ms,
        &path,
        cover,
        Card(app).gray_tag().as_bytes(),
        |path, cache| {
            NonNull::new(unsafe { xp_native_sleep_codec(path.wire().data, cache.wire().data) })
                .map(Codec)
        },
    )
    .ok()
}
