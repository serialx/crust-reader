//! Reader decoder bindings; codec bodies are shared with the native consumers.
use super::*;
use xp_core::{gif::Diagnostic as GifEvent, image, png::Diagnostic as PngEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Format {
    Png,
    Jpeg,
    Gif,
}
// The recovery decoder reads an optional book member and emits the usual packed cache rows in memory.
#[repr(C)]
pub(super) struct Readback {
    pub context: *mut c_void,
    pub read: Option<unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize) -> usize>,
    pub write: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> bool,
    pub size: u32,
}
pub(super) fn format(path: &[u8]) -> Option<Format> {
    let extension = &path[path.iter().rposition(|b| *b == b'.')?..];
    if extension.eq_ignore_ascii_case(b".png") {
        Some(Format::Png)
    } else if extension.eq_ignore_ascii_case(b".gif") {
        Some(Format::Gif)
    } else if extension.eq_ignore_ascii_case(b".jpg") || extension.eq_ignore_ascii_case(b".jpeg") {
        Some(Format::Jpeg)
    } else {
        None
    }
}
// Values match XpPageImageCodecEvent in xp_page_paint.h.
#[repr(u32)]
enum Event {
    Begin = 50,
    Open = 51,
    Seek = 52,
    Read = 53,
    ProbeOpen = 54,
    ProbeRead = 55,
    ProbeValidation = 56,
}
#[repr(C)]
pub(super) struct Log {
    image: *const Image,
    pub(super) cache: *const u8,
    input: *mut FileStorage,
    input_size: u32,
    free_heap: u32,
    elapsed: u32,
    color: i32,
    depth: i32,
    format: Format,
    seek_failed: u8,
}
extern "C" {
    fn xp_native_page_image_codec_log(log: *const Log, event: u32, a: u32, b: u32, c: u32, d: u32);
}
pub(super) struct Decode<'a, 'b> {
    pub(super) readback: Option<&'a Readback>,
    pub(super) physical: &'a mut Physical<'b>,
    pub(super) cache: Pin<&'a mut File>,
    pub(super) log: Log,
    pub(super) last_yield: u32,
    decode_start: u32,
    decoding: bool,
    pub(super) viewer: bool,
    pub(super) ordinary_file: bool,
    pub(super) written: bool,
}
impl<'a, 'b> Decode<'a, 'b> {
    pub(super) fn new(
        physical: &'a mut Physical<'b>,
        cache: Pin<&'a mut File>,
        format: Format,
    ) -> Self {
        let input = physical.file.as_mut().pointer();
        let log = Log {
            image: &physical.image,
            cache: physical.cache,
            input,
            input_size: 0,
            free_heap: 0,
            elapsed: 0,
            color: -1,
            depth: 0,
            format,
            seek_failed: 0,
        };
        let mut context = Decode {
            readback: None,
            physical,
            cache,
            log,
            last_yield: 0,
            decode_start: 0,
            decoding: false,
            viewer: false,
            ordinary_file: false,
            written: false,
        };
        context.cache_op(FileOp::Init);
        context
    }
}
impl Decode<'_, '_> {
    pub(super) fn callbacks(raw: *mut Self) -> crate::image::Callbacks {
        crate::image::Callbacks {
            context: raw.cast(),
            target: Self::target,
            io: Self::write,
            diagnostic: Some(Self::diagnostic),
        }
    }
    pub(super) fn config(&mut self) -> image::Config {
        let target = self.physical.target();
        let (screen_width, screen_height) = if target.orientation & 1 == 0 {
            (target.height, target.width)
        } else {
            (target.width, target.height)
        };
        let image = &self.physical.image;
        image::Config {
            x: image.x,
            y: image.y,
            max_width: image.width,
            max_height: image.height,
            screen_width,
            screen_height,
            crop_x: 0.0,
            crop_y: 0.0,
            exact: 1,
            dither: 1,
            alpha: 0,
            kind: self.log.format as u8,
        }
    }
    fn emit(&self, event: u32, a: u32, b: u32, c: u32, d: u32) {
        unsafe { xp_native_page_image_codec_log(&self.log, event, a, b, c, d) }
    }
    fn cache_op(&mut self, op: FileOp) -> usize {
        let file = self.cache.as_mut().pointer();
        let path = self.log.cache;
        // SAFETY: the pinned file and terminated cache path outlive the native call.
        unsafe { xp_native_page_image_file(file, op, path, ptr::null_mut(), 0) }
    }
    unsafe extern "C" fn target(raw: *mut c_void, out: *mut ImageTarget) {
        *out = (&mut *raw.cast::<Self>()).physical.target();
    }
    pub(super) unsafe extern "C" fn progress(raw: *mut c_void) {
        let this = &mut *raw.cast::<Self>();
        let now = this.physical.scalar(FileOp::Now, 0) as u32;
        if now.wrapping_sub(this.last_yield) >= 250 {
            this.last_yield = now;
            this.physical.scalar(FileOp::Yield, 0);
        }
    }
    unsafe extern "C" fn read(
        raw: *mut c_void,
        offset: u32,
        bytes: *mut u8,
        length: usize,
    ) -> usize {
        let this = &mut *raw.cast::<Self>();
        if let Some(source) = this.readback.filter(|source| source.read.is_some()) {
            return (source.read.unwrap())(source.context, offset, bytes, length);
        }
        let file = this.physical.file.as_mut().pointer();
        this.log.seek_failed = u8::from(
            this.physical.scalar(FileOp::Position, 0) != offset as usize
                && this.physical.scalar(FileOp::Seek, offset as usize) == 0,
        );
        if this.log.seek_failed != 0 {
            if this.decoding && this.log.format == Format::Gif {
                this.emit(Event::Seek as u32, offset, 0, 0, 0);
            }
            return 0;
        }
        let count =
            xp_native_page_image_file(file, FileOp::ReadRaw, ptr::null(), bytes, length) as isize;
        if this.log.format == Format::Gif {
            if count < 0 && this.decoding {
                this.emit(Event::Read as u32, offset, length as u32, 0, 0);
            }
            Self::progress(raw);
        }
        count.max(0) as usize
    }
    unsafe extern "C" fn write(
        raw: *mut c_void,
        operation: u32,
        bytes: *const u8,
        length: usize,
    ) -> bool {
        let this = &mut *raw.cast::<Self>();
        if let Some(output) = this.readback {
            let accepted = (output.write)(output.context, operation, bytes, length);
            // A successful close certifies that the resident sink has all rows.
            this.written = operation == 2 && accepted;
            return accepted;
        }
        match operation {
            // A cacheless buffered replay supplies pixels for a decode that already tried the write.
            0 => this.physical.write_cache && this.cache_op(FileOp::OpenCacheWrite) != 0,
            1 => {
                xp_native_page_image_write(this.cache.as_mut().pointer().cast(), bytes, length) != 0
            }
            2 => this.cache_op(FileOp::Close) != 0,
            3 => {
                if this.cache_op(FileOp::IsOpen) != 0 {
                    this.cache_op(FileOp::Close);
                }
                this.cache_op(FileOp::Remove);
                true
            }
            _ => false,
        }
    }
    unsafe extern "C" fn diagnostic(raw: *mut c_void, event: u32, a: u32, b: u32, c: u32, d: u32) {
        let this = &mut *raw.cast::<Self>();
        if event == image::Diagnostic::RowAllocation as u32
            || ((this.readback.is_some() || this.viewer)
                && event == image::Diagnostic::CacheAllocation as u32)
            || (this.log.format == Format::Gif
                && (event == GifEvent::DecoderAlloc as u32
                    || event == GifEvent::PipelineAlloc as u32))
            || (this.log.format == Format::Png
                && (!this.viewer || event == PngEvent::DecoderAlloc as u32)
                && [
                    PngEvent::DecoderAlloc,
                    PngEvent::PipelineAlloc,
                    PngEvent::RowBuffer,
                ]
                .iter()
                .any(|code| *code as u32 == event))
        {
            this.physical.shortage = true;
        }
        if this.log.format == Format::Png {
            if event == PngEvent::FrameFormat as u32 {
                this.log.color = a as i32;
                this.log.depth = b as i32;
                return;
            }
            if event == PngEvent::DecodeStart as u32 {
                this.decode_start = this.physical.scalar(FileOp::Now, 0) as u32;
                return;
            }
            if event == PngEvent::DecodeComplete as u32 {
                this.log.elapsed =
                    (this.physical.scalar(FileOp::Now, 0) as u32).wrapping_sub(this.decode_start);
            }
        } else if event == GifEvent::DecodeStart as u32 {
            this.decoding = true;
            return;
        }
        this.emit(event, a, b, c, d);
    }
}
impl Drop for Decode<'_, '_> {
    fn drop(&mut self) {
        // The pipeline is done; JPEGDEC already closed its input through Jpeg::drop.
        self.cache_op(FileOp::Drop);
        // A book member replaces the input file, which then was never opened.
        let member = self.readback.is_some_and(|source| source.read.is_some());
        if self.log.format != Format::Jpeg && !member {
            self.physical.scalar(FileOp::Close, 0);
        }
    }
}
#[inline(never)]
pub(super) fn render(physical: &mut Physical<'_>, format: Format) -> bool {
    render_into(physical, format, None)
}

#[inline(never)]
pub(super) fn render_into(
    physical: &mut Physical<'_>,
    format: Format,
    readback: Option<&Readback>,
) -> bool {
    let mut cache = core::pin::pin!(File {
        storage: FileStorage {
            words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }]
        },
        pinned: PhantomPinned,
    });
    let mut context = Decode::new(physical, cache.as_mut(), format);
    context.readback = readback;
    context.emit(Event::Begin as u32, 0, 0, 0, 0);
    if format == Format::Jpeg {
        let config = context.config();
        return super::jpeg::render(&mut context, config);
    }
    render_bitmap(&mut context, format, None)
}

// Keep the PNG and GIF callback tables off the buffered JPEG stack.
#[inline(never)]
pub(super) fn render_bitmap(
    context: &mut Decode<'_, '_>,
    format: Format,
    options: Option<&image::Config>,
) -> bool {
    let input = context.log.input;
    if format == Format::Png {
        context.last_yield = context.physical.scalar(FileOp::Now, 0) as u32;
    }
    let op = if format == Format::Png {
        FileOp::OpenPng
    } else {
        FileOp::OpenGif
    };
    let size = if let Some(source) = context.readback.filter(|source| source.read.is_some()) {
        source.size as usize
    } else {
        if unsafe {
            xp_native_page_image_file(
                input,
                op,
                context.physical.image.path,
                ptr::null_mut(),
                usize::from(context.ordinary_file),
            )
        } == 0
        {
            context.emit(Event::Open as u32, 0, 0, 0, 0);
            return false;
        }
        context.physical.scalar(FileOp::Size, 0)
    };
    if format == Format::Png && size > u32::MAX as usize {
        context.emit(Event::Open as u32, 0, 0, 0, 0);
        return false;
    }
    if format == Format::Gif {
        context.log.input_size = size as u32;
        context.log.free_heap = context.physical.scalar(FileOp::FreeInternalHeap, 0) as u32;
    }
    let config = options.copied().unwrap_or_else(|| context.config());
    let raw = ptr::from_mut(&mut *context).cast();
    let cache = unsafe { *context.log.cache != 0 };
    unsafe {
        if format == Format::Png {
            let services = crate::png::Services {
                context: raw,
                read: Decode::read,
                target: Some(Decode::target),
                write: Decode::write,
                progress: Decode::progress,
                size: size as u32,
                diagnostic: Some(Decode::diagnostic),
            };
            crate::png::xp_png_render(&services, &config, cache)
        } else {
            let input = crate::gif::Input {
                context: raw,
                read: Decode::read,
                poll: Decode::progress,
                diagnostic: Some(Decode::diagnostic),
            };
            let output = crate::image::Callbacks {
                context: raw,
                target: Decode::target,
                io: Decode::write,
                diagnostic: Some(Decode::diagnostic),
            };
            crate::gif::xp_gif_frame(&input, &config, &output, cache)
        }
    }
}

pub(super) fn probe(
    physical: &mut Physical<'_>,
    format: Format,
    width: &mut u16,
    height: &mut u16,
) -> bool {
    let mut cache = core::pin::pin!(File {
        storage: FileStorage {
            words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }]
        },
        pinned: PhantomPinned,
    });
    let mut context = Decode::new(physical, cache.as_mut(), format);
    probe_context(&mut context, format, width, height)
}
pub(super) fn probe_context(
    context: &mut Decode<'_, '_>,
    format: Format,
    width: &mut u16,
    height: &mut u16,
) -> bool {
    if format == Format::Jpeg {
        return super::jpeg::probe(context, width, height);
    }
    let op = if format == Format::Png {
        FileOp::OpenPng
    } else {
        FileOp::OpenGif
    };
    if unsafe {
        xp_native_page_image_file(
            context.log.input,
            op,
            context.physical.image.path,
            ptr::null_mut(),
            usize::from(context.ordinary_file),
        )
    } == 0
    {
        context.emit(Event::ProbeOpen as u32, 0, 0, 0, 0);
        return false;
    }
    let raw = ptr::from_mut(&mut *context).cast();
    let (mut w, mut h) = (0u32, 0u32);
    let found = if format == Format::Png {
        let size = context.physical.scalar(FileOp::Size, 0);
        size <= u32::MAX as usize
            && unsafe {
                crate::png::xp_png_dimensions(raw, Decode::read, size as u32, &mut w, &mut h)
            }
    } else {
        let input = crate::gif::Input {
            context: raw,
            read: Decode::read,
            poll: Decode::progress,
            diagnostic: Some(Decode::diagnostic),
        };
        let mut info = xp_core::gif::Info::default();
        let found = unsafe { crate::gif::xp_gif_inspect(&input, &mut info) };
        let rewound = context.physical.scalar(FileOp::Seek, 0) != 0;
        w = u32::from(info.width);
        h = u32::from(info.height);
        rewound && found
    };
    if !found {
        context.emit(Event::ProbeRead as u32, 0, 0, 0, 0);
        return false;
    }
    let status = crate::book_policy::image_dimensions(w as i32 as i64, h as i32 as i64);
    if status != 0 {
        context.emit(Event::ProbeValidation as u32, w, h, u32::from(status), 0);
        return false;
    }
    *width = w as u16;
    *height = h as u16;
    true
}
