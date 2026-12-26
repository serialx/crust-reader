//! JPEGDEC is a physical stream; Rust owns its pipeline and release order.
use super::{decode::*, *};
use xp_core::image::{Config as ImageConfig, Pipeline};

#[repr(C)]
struct Native {
    decoder: *mut c_void,
    path: *const u8,
    rows: *mut c_void,
    width: i32,
    height: i32,
    result: i32,
    error: i32,
    progressive: u8,
    readback: *const Readback,
}
#[repr(u32)]
enum Operation {
    Allocate,
    Open,
    Facts,
    Configure,
    Decode,
    Close,
    Free,
}
extern "C" {
    fn xp_native_page_jpeg(native: *mut Native, operation: Operation, argument: u32) -> u32;
    fn xp_native_page_jpeg_log(native: *const Native, event: u32, argument: u32);
}
struct Rows<'b, 'c> {
    decode: *mut Decode<'b, 'c>,
    drawing: Option<crate::image::Context>,
}
struct Jpeg<'b, 'c> {
    rows: *mut Rows<'b, 'c>,
    native: Native,
    config: ImageConfig,
    opened: bool,
    started: u32,
    elapsed: u32,
}
impl Jpeg<'_, '_> {
    // The new pipeline is returned by value. Keep that copy off the frame of
    // operation(), which stays below the file open and the whole decode.
    #[inline(never)]
    unsafe fn start(&mut self, progressive: bool) -> u32 {
        let mut callbacks = Decode::callbacks((*self.rows).decode);
        (*self.rows).drawing = Pipeline::new(
            self.config,
            self.native.width,
            self.native.height,
            progressive,
            &mut callbacks,
        )
        .map(|pipeline| crate::image::Context {
            pipeline,
            callbacks,
        });
        u32::from((*self.rows).drawing.is_some())
    }
    fn native(&mut self, operation: Operation, argument: u32) -> u32 {
        unsafe { xp_native_page_jpeg(&mut self.native, operation, argument) }
    }
    unsafe extern "C" fn diagnostic(raw: *mut c_void, event: u32, argument: u32) {
        let this = &mut *raw.cast::<Self>();
        if matches!(event, 0 | 1 | 5 | 11) {
            (*(*this.rows).decode).physical.shortage = true;
        }
        xp_native_page_jpeg_log(
            &this.native,
            event,
            if event == 10 { this.elapsed } else { argument },
        );
    }
    unsafe extern "C" fn operation(raw: *mut c_void, operation: u32, argument: u32) -> u32 {
        let this = &mut *raw.cast::<Self>();
        // Values are the unchanged xp_book_jpeg operation table.
        match operation {
            0 => (*(*this.rows).decode).physical.scalar(FileOp::FreeHeap, 0) as u32,
            1 => this.native(Operation::Allocate, 0),
            2 => {
                this.opened = true;
                this.native.rows = this.rows.cast();
                let decode = &mut *(*this.rows).decode;
                let stream = if !decode.viewer {
                    0
                } else if decode.physical.target().rows == 0 {
                    2
                } else {
                    1
                };
                let result = this.native(Operation::Open, stream);
                this.opened = result < 2;
                decode.physical.shortage |= result == 2;
                u32::from(result == 1)
            }
            3 => {
                this.native(Operation::Facts, 0);
                let status = crate::book_policy::xp_book_image_dimensions(
                    this.native.width as i64,
                    this.native.height as i64,
                );
                if status != 0 {
                    xp_native_page_jpeg_log(
                        &this.native,
                        XP_PAGE_JPEG_BAD_DIMENSIONS,
                        status as u32,
                    );
                }
                u32::from(status == 0)
            }
            4 => this.native.progressive as u32,
            5 => 0,
            6 => this.start(argument != 0),
            7 => {
                let drawing = (*this.rows)
                    .drawing
                    .as_mut()
                    .expect("initialized JPEG pipeline");
                u32::from(drawing.pipeline.prepare(&mut drawing.callbacks))
            }
            8 => {
                (*this.rows)
                    .drawing
                    .as_ref()
                    .expect("initialized JPEG pipeline")
                    .pipeline
                    .plan
                    .denominator as u32
            }
            9 => {
                this.native.rows = this.rows.cast();
                this.native(Operation::Configure, argument)
            }
            10 => u32::from(*(*(*this.rows).decode).log.cache != 0),
            11 => {
                let drawing = (*this.rows)
                    .drawing
                    .as_mut()
                    .expect("initialized JPEG pipeline");
                u32::from(drawing.pipeline.start_cache(&mut drawing.callbacks))
            }
            12 => {
                this.started = (*(*this.rows).decode).physical.scalar(FileOp::Now, 0) as u32;
                (*(*this.rows).decode).last_yield = this.started;
                0
            }
            13 => this.native(
                Operation::Decode,
                (*this.rows)
                    .drawing
                    .as_ref()
                    .expect("initialized JPEG pipeline")
                    .pipeline
                    .plan
                    .denominator as u32,
            ),
            14 => {
                this.elapsed = ((*(*this.rows).decode).physical.scalar(FileOp::Now, 0) as u32)
                    .wrapping_sub(this.started);
                0
            }
            15 => {
                let drawing = (*this.rows)
                    .drawing
                    .as_mut()
                    .expect("initialized JPEG pipeline");
                let written = drawing.pipeline.finish(&mut drawing.callbacks);
                (*(*this.rows).decode).written = written;
                u32::from(written)
            }
            16 => u32::from(
                (*this.rows)
                    .drawing
                    .as_ref()
                    .expect("initialized JPEG pipeline")
                    .pipeline
                    .success(),
            ),
            _ => 0,
        }
    }
}
impl Drop for Jpeg<'_, '_> {
    fn drop(&mut self) {
        if self.opened {
            self.native(Operation::Close, 0);
        }
        if let Some(drawing) = unsafe { (*self.rows).drawing.as_mut() } {
            drawing.pipeline.abort(&mut drawing.callbacks);
        }
        unsafe { (*self.rows).drawing = None };
        self.native(Operation::Free, 0);
    }
}
#[no_mangle]
unsafe extern "C" fn xp_page_image_jpeg_row(
    raw: *mut c_void,
    row: *const crate::image::Row,
) -> i32 {
    // SAFETY: readerJpegDraw passes the live row and the decoder's disjoint
    // Rows context. JPEGDEC does not reuse the pixels until this call returns.
    let this = &mut *raw.cast::<Rows<'_, '_>>();
    Decode::progress(this.decode.cast());
    match (this.drawing.as_mut(), row.as_ref()) {
        (Some(drawing), Some(row)) => i32::from(drawing.push(row)),
        _ => 0,
    }
}
#[inline(never)]
pub(super) fn render(decode: &mut Decode<'_, '_>, config: ImageConfig) -> bool {
    // Rows stay disjoint from the native operation record during decoder callbacks.
    let mut rows = Rows {
        decode: ptr::from_mut(decode),
        drawing: None,
    };
    let mut context = Jpeg {
        native: Native {
            decoder: ptr::null_mut(),
            path: unsafe { (*rows.decode).physical.image.path },
            readback: unsafe { (*rows.decode).readback.map_or(ptr::null(), ptr::from_ref) },
            rows: ptr::null_mut(),
            width: 0,
            height: 0,
            result: 0,
            error: 0,
            progressive: 0,
        },
        rows: ptr::from_mut(&mut rows),
        config,
        opened: false,
        started: 0,
        elapsed: 0,
    };
    let services = crate::book_parser::Services {
        ctx: ptr::from_mut(&mut context).cast(),
        operation: Some(Jpeg::operation),
        millis: None,
        diagnostic: Some(Jpeg::diagnostic),
    };
    unsafe { crate::book_parser::xp_book_jpeg(&services, 1) != 0 }
}
const XP_PAGE_JPEG_BAD_DIMENSIONS: u32 = 12;

struct Probe<'a, 'b> {
    decode: *mut Decode<'a, 'b>,
    native: Native,
    opened: bool,
}
impl Probe<'_, '_> {
    unsafe extern "C" fn operation(raw: *mut c_void, op: u32, _: u32) -> u32 {
        let this = &mut *raw.cast::<Self>();
        match op {
            0 => (*this.decode).physical.scalar(FileOp::FreeHeap, 0) as u32,
            1 => xp_native_page_jpeg(&mut this.native, Operation::Allocate, 0),
            2 => {
                this.opened = true;
                xp_native_page_jpeg(
                    &mut this.native,
                    Operation::Open,
                    u32::from((*this.decode).viewer),
                )
            }
            3 => {
                xp_native_page_jpeg(&mut this.native, Operation::Facts, 0);
                let status = crate::book_policy::xp_book_image_dimensions(
                    this.native.width as i64,
                    this.native.height as i64,
                );
                if status != 0 {
                    xp_native_page_jpeg_log(
                        &this.native,
                        XP_PAGE_JPEG_BAD_DIMENSIONS,
                        u32::from(status),
                    );
                }
                u32::from(status == 0)
            }
            _ => 0,
        }
    }
    unsafe extern "C" fn diagnostic(raw: *mut c_void, event: u32, argument: u32) {
        let this = &*raw.cast::<Self>();
        if (*this.decode).viewer && matches!(event, 0 | 1 | 5 | 11) {
            (*this.decode).physical.shortage = true;
        }
        xp_native_page_jpeg_log(&this.native, event, argument);
    }
}
impl Drop for Probe<'_, '_> {
    fn drop(&mut self) {
        unsafe {
            if self.opened {
                xp_native_page_jpeg(&mut self.native, Operation::Close, 0);
            }
            xp_native_page_jpeg(&mut self.native, Operation::Free, 0);
        }
    }
}
pub(super) fn probe(decode: &mut Decode<'_, '_>, width: &mut u16, height: &mut u16) -> bool {
    let mut context = Probe {
        native: Native {
            decoder: ptr::null_mut(),
            path: decode.physical.image.path,
            readback: ptr::null(),
            rows: ptr::null_mut(),
            width: 0,
            height: 0,
            result: 0,
            error: 0,
            progressive: 0,
        },
        decode: ptr::from_mut(decode),
        opened: false,
    };
    let services = crate::book_parser::Services {
        ctx: ptr::from_mut(&mut context).cast(),
        operation: Some(Probe::operation),
        millis: None,
        diagnostic: Some(Probe::diagnostic),
    };
    let found = unsafe { crate::book_parser::xp_book_jpeg(&services, 0) != 0 };
    if found {
        *width = context.native.width as u16;
        *height = context.native.height as u16;
    }
    found
}
