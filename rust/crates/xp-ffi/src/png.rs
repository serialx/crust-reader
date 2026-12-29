//! PNG byte I/O remains with the caller; decoding and row processing stay in Rust.
extern crate alloc;
use alloc::vec::Vec;
use core::{ffi::c_void, ptr, slice};
use xp_core::{
    image::{self, cache::ByteSink, frame::Target, Pipeline, Sink},
    png::{self, bmp, Diagnostic, Mode, Source},
};

type Read = unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize) -> usize;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callbacks {
    pub(crate) context: *mut c_void,
    pub(crate) read: Read,
    pub(crate) target: Option<unsafe extern "C" fn(*mut c_void, *mut Target)>,
    pub(crate) write: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> bool,
    pub(crate) progress: unsafe extern "C" fn(*mut c_void),
    pub(crate) size: u32,
    pub(crate) diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32)>,
}
// The decoder and writer each mutate their own handle. Both use the callbacks
// captured at entry, even if the caller replaces its original table.
struct Services<'a>(&'a Callbacks);

impl Source for Services<'_> {
    fn diagnostic(&mut self, event: Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        if let Some(callback) = self.0.diagnostic {
            // SAFETY: The snapshot and its context live through this synchronous notification.
            unsafe { callback(self.0.context, event as u32, a, b, c, d) };
        }
    }
    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> usize {
        let io = self.0;
        // SAFETY: The callback writes at most the length of this exclusive slice.
        unsafe { (io.read)(io.context, offset, bytes.as_mut_ptr(), bytes.len()) }
    }
    fn progress(&mut self) {
        // SAFETY: The context remains live until decoding returns.
        unsafe { (self.0.progress)(self.0.context) };
    }
    fn len(&self) -> u32 {
        self.0.size
    }
}
impl ByteSink for Services<'_> {
    fn image_diagnostic(&mut self, event: image::Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        if let Some(callback) = self.0.diagnostic {
            // SAFETY: The snapshot and its context live through this synchronous notification.
            unsafe { callback(self.0.context, event as u32, a, b, c, d) };
        }
    }
    fn open(&mut self) -> bool {
        let io = self.0;
        // SAFETY: Open takes no payload and uses the live context.
        unsafe { (io.write)(io.context, 0, ptr::null(), 0) }
    }
    fn write(&mut self, bytes: &[u8]) -> bool {
        let io = self.0;
        // SAFETY: Write borrows the slice only for the duration of this call.
        unsafe { (io.write)(io.context, 1, bytes.as_ptr(), bytes.len()) }
    }
    fn close(&mut self) -> bool {
        let io = self.0;
        // SAFETY: Close takes no payload and uses the live context.
        unsafe { (io.write)(io.context, 2, ptr::null(), 0) }
    }
    fn abort(&mut self) {
        let io = self.0;
        // SAFETY: Abort takes no payload and uses the live context.
        unsafe {
            (io.write)(io.context, 3, ptr::null(), 0);
        }
    }
}
// SAFETY: xp_png_render requires callbacks to lend exclusive target memory.
unsafe impl Sink for Services<'_> {
    // The viewer stack audit binds the target callback at each pipeline call site.
    #[inline(always)]
    fn target(&mut self) -> Target {
        let mut target = Target {
            data: ptr::null_mut(),
            len: 0,
            stride: 0,
            origin: 0,
            rows: 0,
            width: 0,
            height: 0,
            mode: 0,
            orientation: 0,
            absolute: 0,
        };
        if let Some(callback) = self.0.target {
            // SAFETY: The callback fills this target and lends its buffer exclusively.
            unsafe { callback(self.0.context, &mut target) };
        }
        target
    }
}
impl bmp::Output for Services<'_> {
    fn diagnostic(&mut self, event: Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        Source::diagnostic(self, event, a, b, c, d);
    }
    fn write(&mut self, bytes: &[u8]) -> bool {
        ByteSink::write(self, bytes)
    }
    fn yield_rows(&mut self) {
        self.progress();
    }
}

struct Input {
    context: *mut c_void,
    read: Read,
    size: u32,
}
impl Source for Input {
    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> usize {
        unsafe { (self.read)(self.context, offset, bytes.as_mut_ptr(), bytes.len()) }
    }
    fn len(&self) -> u32 {
        self.size
    }
}

/// # Safety
/// Read/context remain live for this call; read writes at most len bytes and
/// returns their count. Width and height are disjoint writable u32 records.
#[no_mangle]
pub unsafe extern "C" fn xp_png_dimensions(
    context: *mut c_void,
    read: Read,
    size: u32,
    width: *mut u32,
    height: *mut u32,
) -> bool {
    if width.is_null() || height.is_null() {
        return false;
    }
    let mut input = Input {
        context,
        read,
        size,
    };
    let Some(info) = png::info(&mut input, Mode::Frame) else {
        return false;
    };
    *width = info.width;
    *height = info.height;
    true
}

/// # Safety
/// Services/config are valid records. Context and file remain live; callbacks
/// cannot reenter. Target lends exclusive writable storage; IO preserves its loan.
#[no_mangle]
pub unsafe extern "C" fn xp_png_render(
    services: *const Callbacks,
    config: *const image::Config,
    cache: bool,
) -> bool {
    if services.is_null() || config.is_null() {
        return false;
    }
    let snapshot = *services;
    if snapshot.target.is_none() {
        return false;
    }
    render(
        Services(&snapshot),
        *config,
        cache,
        &mut Services(&snapshot),
        None,
    )
    .is_ok()
}

/// The result of xp_png_overlay. Zero is success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fault {
    None,
    Data,
    Memory,
    Window,
}

fn render(
    mut input: Services<'_>,
    config: image::Config,
    cache: bool,
    sink: &mut impl Sink,
    keep: Option<&mut Vec<u8>>,
) -> Result<(), Fault> {
    let Some(info) = png::info(&mut input, Mode::Frame) else {
        input.diagnostic(Diagnostic::Open, 0, 0, 0, 0);
        return Err(Fault::Data);
    };
    if info.width == 0
        || info.height == 0
        || info.width > 32767
        || info.height > 32767
        || u64::from(info.width) * u64::from(info.height) > 8388608
    {
        input.diagnostic(Diagnostic::FrameDimensions, info.width, info.height, 0, 0);
        return Err(Fault::Data);
    }
    input.diagnostic(
        Diagnostic::FrameFormat,
        u32::from(info.color),
        u32::from(info.depth),
        0,
        0,
    );
    let Some(mut pipeline) =
        Pipeline::new(config, info.width as i32, info.height as i32, false, sink)
    else {
        return Err(Fault::Data);
    };
    let mut window_failed = false;
    let Some(mut decoder) =
        png::Decoder::open(info, Mode::Frame, None, &mut input, &mut window_failed)
    else {
        if window_failed {
            return Err(Fault::Window);
        }
        return Err(if info.frame_supported() {
            Fault::Memory
        } else {
            Fault::Data
        });
    };
    if !pipeline.prepare(sink) {
        return Err(Fault::Memory);
    }
    if cache && config.alpha == 0 && !pipeline.start_cache(sink) {
        input.diagnostic(Diagnostic::Cache, 0, 0, 0, 0);
    }
    input.diagnostic(Diagnostic::DecodeStart, 0, 0, 0, 0);
    let mut paint_row = |row: image::Row<'_>, _: usize| pipeline.row(row, sink);
    #[cfg(feature = "display-uc8253")]
    let ok = decode_rows(&mut decoder, &mut input, &mut paint_row);
    #[cfg(not(feature = "display-uc8253"))]
    let ok = decoder.decode(&mut input, paint_row);
    input.diagnostic(
        if ok {
            Diagnostic::DecodeComplete
        } else {
            Diagnostic::DecodeFailed
        },
        0,
        0,
        0,
        0,
    );
    if ok {
        pipeline.finish(sink);
    }
    let success = ok && pipeline.success();
    pipeline.abort(sink);
    if success {
        if let Some(out) = keep {
            decoder.release_window(out);
        }
        Ok(())
    } else {
        Err(Fault::Data)
    }
}

// The panel and packed cover share one decoder. The pixel loop stays specialized per output.
#[cfg(feature = "display-uc8253")]
#[inline(never)]
fn decode_rows(
    decoder: &mut png::Decoder,
    input: &mut Services<'_>,
    output: &mut dyn FnMut(image::Row<'_>, usize) -> bool,
) -> bool {
    decoder.decode(input, output)
}

#[cfg(feature = "display-uc8253")]
pub(crate) mod overlay {
    use super::*;

    type Row = unsafe extern "C" fn(*mut c_void, i32) -> *mut u8;
    struct Packed<'a> {
        io: Services<'a>,
        owner: *mut c_void,
        row: Row,
        coverage: Option<Row>,
        mask_stride: usize,
        stride: usize,
        height: i32,
        failed: bool,
    }
    impl ByteSink for Packed<'_> {
        fn image_diagnostic(&mut self, event: image::Diagnostic, a: u32, b: u32, c: u32, d: u32) {
            self.io.image_diagnostic(event, a, b, c, d);
        }
        fn open(&mut self) -> bool {
            false
        }
        fn write(&mut self, _: &[u8]) -> bool {
            false
        }
        fn close(&mut self) -> bool {
            false
        }
        fn abort(&mut self) {}
    }
    // SAFETY: The cover owns the packed pixels for this synchronous decode. There is no framebuffer target.
    unsafe impl Sink for Packed<'_> {
        fn target(&mut self) -> Target {
            self.io.target()
        }
        fn packed_row(&mut self, y: i32) -> Option<image::PackedRow<'_>> {
            if y < 0 || y >= self.height {
                return None;
            }
            let bytes = unsafe { (self.row)(self.owner, y) };
            if bytes.is_null() {
                self.failed = true;
                return None;
            }
            let coverage = if let Some(row) = self.coverage {
                let mask = unsafe { row(self.owner, y) };
                if mask.is_null() {
                    self.failed = true;
                    return None;
                }
                Some(unsafe { slice::from_raw_parts_mut(mask, self.mask_stride) })
            } else {
                None
            };
            Some(image::PackedRow {
                levels: unsafe { slice::from_raw_parts_mut(bytes, self.stride) },
                coverage,
            })
        }
    }

    /// The two row callbacks lend disjoint, exclusive storage until the next row or return.
    /// Levels use two bits per pixel and optional coverage uses one.
    #[no_mangle]
    pub unsafe extern "C" fn xp_png_overlay(
        services: *const Callbacks,
        config: *const image::Config,
        owner: *mut c_void,
        row: Option<Row>,
        coverage: Option<Row>,
    ) -> Fault {
        let (Some(io), Some(config), Some(row)) = (services.as_ref(), config.as_ref(), row) else {
            return Fault::Data;
        };
        if io.target.is_some()
            || config.alpha == 0
            || config.screen_width <= 0
            || config.screen_height <= 0
        {
            return Fault::Data;
        }
        match draw(io, config, owner, row, coverage, None) {
            Fault::Window => Fault::Memory,
            other => other,
        }
    }

    /// # Safety
    /// As for xp_png_overlay. The caller has validated the callbacks and
    /// dimensions. The optional empty Vec receives the finished window.
    #[inline(never)]
    pub(crate) unsafe fn draw(
        io: &Callbacks,
        config: &image::Config,
        owner: *mut c_void,
        row: Row,
        coverage: Option<Row>,
        keep: Option<&mut Vec<u8>>,
    ) -> Fault {
        let mut snapshot = *io;
        // The first refusal already reported the failure. A retry must
        // preserve that diagnostic even if it encounters damaged data.
        if keep.is_some() {
            snapshot.diagnostic = None;
        }
        let mut dest = Packed {
            io: Services(&snapshot),
            owner,
            row,
            coverage,
            mask_stride: (config.screen_width as usize).div_ceil(8),
            height: config.screen_height,
            stride: (config.screen_width as usize).div_ceil(4),
            failed: false,
        };
        let drawn = render(Services(&snapshot), *config, false, &mut dest, keep);
        if dest.failed {
            return Fault::Memory;
        }
        drawn.err().unwrap_or(Fault::None)
    }
}

/// Bytes needed for an optional exclusive BMP scratch loan.
#[no_mangle]
pub extern "C" fn xp_png_scratch_size() -> usize {
    png::scratch_size()
}

/// # Safety
/// Services/config follow xp_png_render. Scratch is null/zero or exclusively
/// writable, aligned storage of xp_png_scratch_size bytes until this call returns.
#[no_mangle]
pub unsafe extern "C" fn xp_png_bmp(
    services: *const Callbacks,
    config: *const bmp::Config,
    scratch: *mut u8,
    scratch_len: usize,
) -> bool {
    if services.is_null() || config.is_null() {
        return false;
    }
    // SAFETY: the caller lends writable scratch and initialized service records.
    let workspace = if scratch.is_null() || scratch_len > isize::MAX as usize {
        None
    } else {
        Some(slice::from_raw_parts_mut(scratch, scratch_len))
    };
    to_bmp(&*services, &*config, workspace, scratch_len)
}

pub(crate) fn to_bmp(
    services: &Callbacks,
    config: &bmp::Config,
    scratch: Option<&mut [u8]>,
    scratch_len: usize,
) -> bool {
    let snapshot = *services;
    let mut source = Services(&snapshot);
    let mut output = Services(&snapshot);
    let Some(info) = png::info(&mut source, Mode::Bmp) else {
        return false;
    };
    if scratch.is_none() && scratch_len != 0 {
        return false;
    }
    let Some(mut decoder) = png::Decoder::with_scratch(info, Mode::Bmp, scratch, &mut source)
    else {
        return false;
    };
    bmp::convert(&mut decoder, &mut source, *config, &mut output)
}

/// # Safety
/// Header lends len readable bytes for this call.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_png_sleep_header(header: *const u8, len: usize) -> bool {
    if header.is_null() || len < 29 || len > isize::MAX as usize {
        return false;
    }
    let bytes = slice::from_raw_parts(header, 29);
    png::sleep_header(bytes)
}
