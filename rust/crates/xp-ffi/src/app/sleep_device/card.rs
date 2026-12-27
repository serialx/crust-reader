//! File and codec loans end before the source file is released. The existing
//! EPUB file leaves own the same HAL handles used by the bitmap decoder.
use super::super::alloc::vec::Vec;
use super::*;
use crate::bitmap::{panel_levels, Hal, Reader};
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
use xp_core::image::bmp::File as _;

extern "C" {
    fn xp_native_sleep_directory(path: *const u8) -> Raw;
    fn xp_native_sleep_next(dir: Raw) -> Raw;
    fn xp_native_sleep_is_directory(file: Raw) -> bool;
    fn xp_native_sleep_name(file: Raw, name: *mut u8, size: usize);
    fn xp_native_sleep_modified(file: Raw) -> u32;
    fn xp_native_sleep_random(bound: u32) -> u32;
    fn xp_native_sleep_gray_tag() -> *const core::ffi::c_char;
    fn xp_native_sleep_panel(width: *mut u16, height: *mut u16);
    fn xp_native_sleep_codec(path: *const u8, cache: *const u8) -> Raw;
    fn xp_native_sleep_codec_drop(codec: Raw);
    fn xp_native_sleep_png(file: Raw, out: *mut crate::png::Callbacks) -> Raw;
    fn xp_native_sleep_png_drop(png: Raw, file: Raw);
}

fn text(path: &CStr) -> abi::Text {
    abi::Text::from_terminated(path.to_bytes_with_nul())
}
pub(super) struct File {
    leaves: &'static XpEpubLeaves,
    raw: Raw,
    /// One reader, or none before `parse` and after `release_probe`.
    bitmap: Vec<Reader>,
    png: Raw,
    header: art::Header,
}
impl File {
    fn new(leaves: &'static XpEpubLeaves, raw: Raw) -> Option<Self> {
        (!raw.is_null()).then_some(raw).map(|raw| Self {
            leaves,
            raw,
            bitmap: Vec::new(),
            png: ptr::null_mut(),
            header: Default::default(),
        })
    }
    fn hal(&self) -> Hal {
        // SAFETY: this record owns the handle; each call ends before the next use.
        unsafe { Hal::new(self.raw) }
    }
    fn reader(&mut self) -> Paint<(&mut Reader, Hal)> {
        let file = self.hal();
        Ok((self.bitmap.first_mut().ok_or(Refused)?, file))
    }
    #[cfg(not(feature = "band-only"))]
    pub(super) fn lend(&mut self) -> Paint<(*mut Reader, Raw)> {
        let file = self.raw;
        Ok((ptr::from_mut(self.reader()?.0), file))
    }
    #[cfg(not(feature = "band-only"))]
    pub(super) fn rewind(&mut self) -> Paint {
        let (reader, mut file) = self.reader()?;
        reader.rewind(&mut file).map_err(|_| Refused)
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
        self.hal().skip(bytes)
    }
    fn byte(&mut self) -> Option<u8> {
        self.hal().byte()
    }
    fn read(&mut self, dest: &mut [u8]) -> usize {
        unsafe { (self.leaves.file_read)(self.raw, dest.as_mut_ptr(), dest.len() as u32) }.max(0)
            as usize
    }
}
impl Picture for File {
    fn parse(&mut self, source: art::Source) -> Paint<bool> {
        self.release_probe();
        let panel = (source == art::Source::Original { thresholds: true }).then(panel_levels);
        let dithering = matches!(source, art::Source::Original { .. });
        self.bitmap = Reader::owned(dithering, panel).ok_or(Refused)?;
        let (reader, mut file) = self.reader()?;
        if reader.parse(&mut file).is_err() {
            self.release_probe();
            return Err(Refused);
        }
        let native = reader.native;
        self.header = art::Header {
            width: reader.width,
            height: reader.height,
            bpp: reader.bpp,
            top_down: reader.top_down,
            row_bytes: reader.file_bytes(),
            gray: reader.gray(),
        };
        Ok(native)
    }
    fn complete(&self) -> bool {
        self.bitmap
            .first()
            .is_some_and(|reader| reader.complete(&mut self.hal()))
    }
    fn release_probe(&mut self) {
        self.bitmap = Vec::new();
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
        let (reader, mut file) = self.reader()?;
        reader.seek_row(&mut file, row).then_some(()).ok_or(Refused)
    }
    fn next(&mut self, packed: &mut [u8], scratch: &mut [u8]) -> Paint {
        let (reader, mut file) = self.reader()?;
        reader
            .next_row(&mut file, packed, scratch)
            .map_err(|_| Refused)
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
        let c = crate::settings::State::cycle(kind == files::Kind::Overlay);
        Cycle {
            count: c.count,
            state: c.state,
        }
    }
    fn save(&self, kind: files::Kind, cycle: Cycle) {
        crate::settings::State::set_cycle(
            kind == files::Kind::Overlay,
            crate::settings::Cycle {
                count: cycle.count,
                state: cycle.state,
            },
        );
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
        let (mut width, mut height) = (0, 0);
        unsafe { xp_native_sleep_panel(&mut width, &mut height) };
        // Portrait, as for book covers.
        crate::bitmap::convert(
            file.hal(),
            out.hal(),
            (height, width),
            crop,
            original.then(panel_levels),
            self.0.runtime.delay_ms,
        )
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
    fn png(&self, file: &mut File) -> Paint<crate::png::Callbacks> {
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
            let services = crate::png::Callbacks {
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
    let path = Text::copy(unsafe { app.epub.open_path().bytes()? }).ok()?;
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
