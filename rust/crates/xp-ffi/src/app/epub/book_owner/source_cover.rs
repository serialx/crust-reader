//! Sleep covers and thumbnails. The native file context and codec stay in place
//! until all synchronous callbacks finish. No parser or decoder keeps a loan.
use super::{
    items::Items,
    load::{HomeCover, SleepCover},
    package::{document, Kind},
    zip::Archive,
    *,
};
use crate::app::home_books::ThumbnailResult;
use core::mem::MaybeUninit;
use xp_core::book::{
    cover::{self, Operation as O},
    css::Span,
};
use xp_core::book_io::txt as text_image;

#[repr(C)]
struct Codec {
    input: *const c_void,
    config: *const c_void,
    output: *const c_void,
    scratch: *mut u8,
    length: usize,
    width: i32,
    height: i32,
    progressive: bool,
}

type Raw = *mut c_void;
#[repr(C)]
struct Leaves {
    init: unsafe extern "C" fn(Raw, Raw, i32, *mut bool, *const SleepCover),
    drop: unsafe extern "C" fn(Raw),
    operation: unsafe extern "C" fn(Raw, u32, u32) -> u8,
    log: unsafe extern "C" fn(Raw, u32, u32),
    open_extract: unsafe extern "C" fn(Raw) -> bool,
    write: unsafe extern "C" fn(Raw, *const u8, usize) -> usize,
    log_gif: unsafe extern "C" fn(Raw, u32),
    close_extract: unsafe extern "C" fn(Raw, bool) -> bool,
    begin: unsafe extern "C" fn(Raw, Raw, *mut Codec, u32, i32, i32, usize) -> bool,
    finish: unsafe extern "C" fn(Raw, u32, bool),
    gif_limit: usize,
    uses_bands: unsafe extern "C" fn() -> bool,
    open_text: unsafe extern "C" fn(Raw, *const u8) -> bool,
    read_source: text_image::Read,
    write_target: text_image::Write,
}

extern "C" {
    static XP_SOURCE_COVER: Leaves;
}

#[repr(C, align(8))]
struct Storage<const N: usize>([MaybeUninit<usize>; N]);

struct Source<'a> {
    object: Raw,
    files: Raw,
    path: &'a Text,
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    now: unsafe extern "C" fn() -> u32,
    protection: Protection,
    cached: Option<&'a [u8]>,
    metadata: Metadata,
    oom: *mut bool,
}

impl HomeCover {
    /// Grid also uses this path, without first probing the metadata cache.
    ///
    /// # Safety
    /// `object` is the live reflowable book for `path` and remains exclusively
    /// borrowed until the native file context has been dropped. Sleep supplies
    /// an Epub directly. Thumbnail callers supply the reflowable BookReader.
    #[inline(never)]
    pub(in crate::app) unsafe fn generate(
        &mut self,
        path: &Text,
        resources: &'static app_abi::Resources,
        object: Raw,
        height: i32,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
        sleep: Option<&SleepCover>,
    ) -> ThumbnailResult {
        let mut storage = Storage([MaybeUninit::uninit(); 64]);
        let files = storage.0.as_mut_ptr().cast();
        let mut oom = false;
        let mut source = Source {
            object,
            files,
            path,
            resources,
            leaves,
            now,
            protection: self
                .protection
                .take()
                .map_or(Protection::Plain, Protection::Encrypted),
            cached: self.href.as_deref(),
            metadata: Metadata::default(),
            oom: &mut oom,
        };
        // The book is the live reflowable variant. The file envelope borrows
        // its cache path and the failure flag through drop, including on error.
        let thumb = sleep.is_none();
        let retry = thumb && (self.href.is_none() || unsafe { (XP_SOURCE_COVER.uses_bands)() });
        let saved = unsafe {
            // Only the band path retries a cached conversion. A source miss
            // reports allocation failure on every board.
            let flag = if retry {
                source.oom
            } else {
                core::ptr::null_mut()
            };
            (XP_SOURCE_COVER.init)(
                files,
                object,
                height,
                flag,
                sleep.map_or(core::ptr::null(), core::ptr::from_ref),
            );
            let ok = if (XP_SOURCE_COVER.operation)(files, O::TargetExists as u32, 0) != 0 {
                true
            } else if txt::is_text(path.bytes()) {
                source.text_image(height, thumb)
            } else if source.cached.is_some() || source.prepare() {
                let services = cover::Services {
                    ctx: core::ptr::addr_of_mut!(source).cast(),
                    operation,
                    href,
                    convert,
                    diagnostic: Some(diagnostic),
                };
                cover::from_href(&services, thumb, height)
            } else {
                false
            };
            (XP_SOURCE_COVER.drop)(files);
            ok
        };
        if let Protection::Encrypted(loan) = source.protection {
            self.protection = Some(loan);
        }
        if saved {
            ThumbnailResult::Saved
        } else if retry && oom {
            ThumbnailResult::OutOfMemory
        } else {
            ThumbnailResult::Failed
        }
    }
}

impl Source<'_> {
    fn items(&self) -> Items<'_> {
        Items {
            path: self.path,
            protection: &self.protection,
            resources: self.resources,
            leaves: self.leaves,
            now: self.now,
        }
    }

    fn setup(&self) {
        let cache = unsafe { (self.resources.book_cache)(self.object, &mut 0) };
        unsafe {
            if (self.resources.path_exists)(cache) == 0 {
                (self.leaves.path_mkdir)(cache);
            }
        }
    }

    fn href(&self) -> &[u8] {
        self.cached.unwrap_or(&self.metadata.cover)
    }

    fn text_image(&self, height: i32, thumb: bool) -> bool {
        let path = match self.cached {
            Some([]) => {
                unsafe {
                    (XP_SOURCE_COVER.log)(
                        self.files,
                        (if thumb {
                            cover::Diagnostic::EmptyThumb
                        } else {
                            cover::Diagnostic::EmptyCover
                        }) as u32,
                        0,
                    )
                };
                return false;
            }
            Some(path) => {
                let Ok(path) = Text::copy(path) else {
                    return false;
                };
                path
            }
            None => {
                let Ok(found) = txt::companion(self.path, self.resources) else {
                    return false;
                };
                if found.is_empty() {
                    return false;
                }
                self.setup();
                found
            }
        };
        let mut context = TextFiles {
            files: self.files,
            path: path.wire(),
            resources: self.resources,
        };
        let io = text_image::FileServices {
            context: core::ptr::addr_of_mut!(context).cast(),
            control: Some(text_operation),
            read: Some(read_source),
            write: Some(write_target),
            size: None,
            diagnostic: None,
        };
        // The path and native file storage stay valid through the last callback.
        unsafe { text_image::convert(&io, xp_core::book::residual::txt_kind(path.bytes()), height) }
    }

    fn prepare(&mut self) -> bool {
        if !self.parse() {
            return false;
        }
        // Close the shared metadata ZIP before opening protected content.
        if matches!(self.protection, Protection::Plain) {
            let Ok(opened) = Protection::open(
                #[cfg(not(feature = "app-test"))]
                self.resources,
                self.leaves,
                self.path,
            ) else {
                return false;
            };
            self.protection = opened;
        }
        self.setup();
        true
    }

    fn parse(&mut self) -> bool {
        let mut archive = Archive::new(self.path, self.resources, self.leaves);
        if !archive.open() {
            unsafe {
                (XP_SOURCE_COVER.log)(self.files, cover::Diagnostic::OpenSourceMetadata as u32, 0)
            };
            return false;
        }
        let mut missing = false;
        let mut metadata = Metadata::default();
        if !document::parse(
            &self.items(),
            Some(&mut archive),
            Kind::Opf,
            false,
            &mut document::Paths::default(),
            &mut metadata,
            None,
            Some(&mut missing),
        ) {
            return false;
        }
        if missing {
            self.setup();
            unsafe { (XP_SOURCE_COVER.operation)(self.files, O::CreateEmpty as u32, 1) };
            return false;
        }
        self.metadata = metadata;
        true
    }

    fn extract_raster(&self) -> bool {
        let io = unsafe { &XP_SOURCE_COVER };
        unsafe {
            if !(io.open_extract)(self.files) {
                return false;
            }
            let success = self.stream(false);
            (io.close_extract)(self.files, true);
            if !success {
                (io.operation)(self.files, O::RemoveSource as u32, 0);
            }
            success
        }
    }

    fn stream(&self, gif: bool) -> bool {
        let io = unsafe { &XP_SOURCE_COVER };
        let mut sink = SinkState {
            files: self.files,
            remaining: if gif { io.gif_limit } else { usize::MAX },
        };
        let mut scratch = ChapterScratch::default();
        let streamed = unsafe {
            self.items().stream_reserved(
                self.href(),
                if gif { 1024 } else { 8192 },
                false,
                append,
                (&mut sink as *mut SinkState).cast(),
                Some(&mut scratch),
            )
        };
        if scratch.zip_allocation_failed {
            unsafe { *self.oom = true };
        }
        streamed
    }
}

unsafe extern "C" fn gif_operation(raw: Raw, op: u32) -> u8 {
    use cover::GifOperation as G;
    let source = &*raw.cast::<Source>();
    let io = &XP_SOURCE_COVER;
    match op {
        x if x == G::Open as u32 => (io.open_extract)(source.files) as u8,
        x if x == G::Stream as u32 => source.stream(true) as u8,
        x if x == G::Close as u32 => (io.close_extract)(source.files, false) as u8,
        x if x == G::Remove as u32 => (io.operation)(source.files, O::RemoveSource as u32, 0),
        x if x == G::Exists as u32 => (io.operation)(source.files, O::ExistsSource as u32, 0),
        _ => 0,
    }
}

unsafe extern "C" fn gif_log(raw: Raw, event: u32) {
    (XP_SOURCE_COVER.log_gif)((*raw.cast::<Source>()).files, event);
}

struct SinkState {
    files: Raw,
    remaining: usize,
}

unsafe extern "C" fn append(raw: Raw, data: *const u8, len: usize) -> u8 {
    let sink = &mut *raw.cast::<SinkState>();
    let budget = sink.remaining;
    if len > budget || (data.is_null() && len != 0) {
        return u8::from(len == 0);
    }
    // SAFETY: the cover writer consumes this borrowed span before returning.
    let written = (XP_SOURCE_COVER.write)(sink.files, data, len);
    sink.remaining = budget.wrapping_sub(written);
    u8::from(written == len)
}

unsafe extern "C" fn operation(raw: Raw, op: u32, arg: u32) -> u8 {
    let source = &*raw.cast::<Source>();
    match op {
        x if x == O::IsText as u32 => 0,
        x if x == O::ExtractRaster as u32 => source.extract_raster() as u8,
        x if x == O::ExtractGif as u32 => cover::extract_gif(&cover::GifExtractServices {
            ctx: raw,
            operation: gif_operation,
            diagnostic: Some(gif_log),
        }) as u8,
        _ => (XP_SOURCE_COVER.operation)(source.files, op, arg),
    }
}

unsafe extern "C" fn href(raw: Raw) -> Span {
    let cover = (*raw.cast::<Source>()).href();
    Span {
        data: cover.as_ptr(),
        len: cover.len(),
    }
}

unsafe extern "C" fn diagnostic(raw: Raw, event: u32, arg: u32) {
    (XP_SOURCE_COVER.log)((*raw.cast::<Source>()).files, event, arg);
}

unsafe extern "C" fn convert(raw: Raw, kind: u32, _: u8, width: i32, height: i32) -> u8 {
    convert_files((*raw.cast::<Source>()).files, kind, width, height) as u8
}

struct TextFiles {
    files: Raw,
    path: app_abi::Text,
    resources: &'static app_abi::Resources,
}

unsafe extern "C" fn read_source(raw: Raw, bytes: *mut u8, length: usize) -> i32 {
    (XP_SOURCE_COVER.read_source)((*raw.cast::<TextFiles>()).files, bytes, length)
}

unsafe extern "C" fn write_target(raw: Raw, bytes: *const u8, length: usize) -> usize {
    (XP_SOURCE_COVER.write_target)((*raw.cast::<TextFiles>()).files, bytes, length)
}

unsafe extern "C" fn text_operation(raw: Raw, action: u32, width: i32, height: i32) -> bool {
    use text_image::ConvertAction as A;
    let ctx = &*raw.cast::<TextFiles>();
    let files = ctx.files;
    let op = XP_SOURCE_COVER.operation;
    match action {
        x if x == A::Exists as u32 => (ctx.resources.path_exists)(ctx.path) != 0,
        x if x == A::Open as u32 => (XP_SOURCE_COVER.open_text)(files, ctx.path.data),
        x if x == A::Jpeg as u32 || x == A::JpegThumb as u32 => {
            convert_files(files, 1, width, height)
        }
        x if x == A::Png as u32 || x == A::PngThumb as u32 => {
            convert_files(files, 2, width, height)
        }
        x if x == A::Close as u32 => {
            op(files, O::CloseSource as u32, 0);
            op(files, O::CloseTarget as u32, 0);
            true
        }
        x if x == A::Remove as u32 => op(files, O::RemoveTarget as u32, 0) != 0,
        _ => false,
    }
}

unsafe fn convert_files(files: Raw, kind: u32, width: i32, height: i32) -> bool {
    let mut storage = Storage([MaybeUninit::uninit(); 32]);
    let ptr = storage.0.as_mut_ptr().cast();
    let mut codec = core::mem::zeroed::<Codec>();
    let io = &XP_SOURCE_COVER;
    if !(io.begin)(
        files,
        ptr,
        &mut codec,
        kind,
        width,
        height,
        xp_core::png::scratch_size(),
    ) {
        return false;
    }
    // Begin initialized exactly the services for this image kind. Finish closes
    // JPEGDEC or releases scratch after the last borrowed row, even on failure.
    // SAFETY: begin lends these records and disjoint PNG scratch until finish.
    let ok = match kind {
        _ if codec.config.is_null() || codec.input.is_null() => false,
        1 => crate::assets::jpeg_bmp(
            codec.width,
            codec.height,
            codec.progressive,
            &*codec.config.cast(),
            &*codec.input.cast(),
        ),
        2 => {
            let scratch = if codec.scratch.is_null() || codec.length > isize::MAX as usize {
                None
            } else {
                Some(core::slice::from_raw_parts_mut(codec.scratch, codec.length))
            };
            crate::png::to_bmp(
                &*codec.input.cast(),
                &*codec.config.cast(),
                scratch,
                codec.length,
            )
        }
        3 if !codec.output.is_null() => crate::gif::to_bmp(
            &*codec.input.cast(),
            &*codec.config.cast(),
            &*codec.output.cast(),
        ),
        _ => false,
    };
    (io.finish)(ptr, kind, ok);
    ok
}
