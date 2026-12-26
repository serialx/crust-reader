//! The panel source of one viewer transfer: a decoded image, or white.
//!
//! The display borrows the descriptor and its strip from `install` until the handle drops.
//! `transfer` holds the storage, so the address in the descriptor stays valid. The render
//! lock serializes every call.
use super::{
    panel::{self, DisplayPlaneSource, DisplaySource},
    physical::{self, GlyphTarget},
    rows::Strip,
};
use core::{
    ffi::c_void,
    marker::PhantomData,
    mem::{size_of, MaybeUninit},
    ptr::{self, NonNull},
    slice,
};

type Raw = *mut c_void;
const ROWS: u16 = 80;
const OK: u32 = 0;
const INVALID: u32 = 1;

pub(super) struct Passes {
    source: DisplayPlaneSource,
    /// Borrowed from the caller. Null paints white.
    image: Raw,
    target: GlyphTarget,
    strip: Strip,
    pass: u8,
    /// `install` already painted the first band.
    first: bool,
    invert: bool,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Passes>() <= 40 * size_of::<usize>());

/// Dropping it detaches the source from the display, then frees the strip.
pub(super) struct Installed<'a>(NonNull<Passes>, PhantomData<&'a mut Passes>);

/// Paint the first band and give the source to the display.
///
/// # Safety
/// The render lock is held. `image` is null or outlives the returned handle.
pub(super) unsafe fn install(slot: &mut MaybeUninit<Passes>, image: Raw) -> Option<Installed<'_>> {
    let target = physical::target();
    let (width, height) = (panel::width(), panel::height());
    let stride = physical::stride() as i32;
    if target.width != width
        || target.height != height
        || target.stride != stride
        || target.buffer_len != (stride * height) as u32
        || target.strip != 0
        || target.scanning != 0
        || target.plane != 0
    {
        return None;
    }
    let strip = Strip::reserve(usize::from(ROWS))?;
    let owner = NonNull::from(slot).cast::<Passes>();
    owner.write(Passes {
        source: DisplayPlaneSource {
            source: DisplaySource {
                struct_size: size_of::<DisplayPlaneSource>() as u32,
                ctx: owner.as_ptr().cast(),
                scratch: strip.as_ptr(),
                capacity: stride as u32 * u32::from(ROWS),
                rows: ROWS,
                width: width as u16,
                paint: Some(feed),
            },
            paint_plane: Some(feed_plane),
        },
        image,
        target,
        strip,
        pass: 0,
        first: true,
        invert: panel::inverted(),
    });
    let ready = {
        let p = owner.as_ref();
        p.paint(p.strip.as_ptr(), panel::first(), panel::first_rows(), 0)
    };
    if !ready || !panel::install(ptr::addr_of_mut!((*owner.as_ptr()).source.source)) {
        ptr::drop_in_place(owner.as_ptr());
        return None;
    }
    Some(Installed(owner, PhantomData))
}
impl Installed<'_> {
    /// Choose the plane of the next `paint` calls: 0 black and white, 1 LSB, 2 MSB.
    pub(super) fn select(&mut self, pass: u8) {
        let p = unsafe { self.0.as_mut() };
        // The X4 can start a plane before it reads the band that `install` painted.
        if p.pass != pass && panel::x4() {
            p.first = false
        }
        p.pass = pass;
    }
}
impl Drop for Installed<'_> {
    fn drop(&mut self) {
        unsafe {
            panel::detach();
            ptr::drop_in_place(self.0.as_ptr())
        }
    }
}

impl Passes {
    unsafe fn paint(&self, buffer: *mut u8, y: u16, rows: u16, pass: u8) -> bool {
        let bytes = usize::from(rows) * physical::stride();
        if self.image.is_null() {
            ptr::write_bytes(buffer, 255, bytes);
            return true;
        }
        let band = GlyphTarget {
            buffer,
            buffer_len: bytes as u32,
            origin_y: y.into(),
            rows: rows.into(),
            strip: 1,
            ..self.target
        };
        panel::raster(self.image, &band, pass)
    }
    unsafe fn finish(&mut self, dest: *mut u8, rows: u16) -> u32 {
        self.first = false;
        if self.invert {
            for b in slice::from_raw_parts_mut(dest, usize::from(rows) * physical::stride()) {
                *b = !*b
            }
        }
        OK
    }
}

/// The display asks for whole bands in the strip and gives up the transfer after a refusal.
#[export_name = "xp_viewer_feed"]
unsafe extern "C" fn feed(raw: Raw, dest: *mut u8, y: u16, rows: u16) -> u32 {
    let p = &mut *raw.cast::<Passes>();
    if dest != p.strip.as_ptr()
        || !(1..=ROWS).contains(&rows)
        || i32::from(y) + i32::from(rows) > panel::height()
        || (if p.first {
            (y, rows) != (panel::first(), panel::first_rows())
        } else {
            !p.paint(dest, y, rows, p.pass)
        })
    {
        panel::abandon();
        return INVALID;
    }
    p.finish(dest, rows)
}
/// The X4 asks for a named plane, also in a part of the strip. It handles a refusal itself.
#[export_name = "xp_viewer_feed_plane"]
unsafe extern "C" fn feed_plane(raw: Raw, dest: *mut u8, y: u16, rows: u16, plane: u8) -> u32 {
    let p = &mut *raw.cast::<Passes>();
    p.first = false;
    if !p.paint(dest, y, rows, plane) {
        return INVALID;
    }
    p.finish(dest, rows)
}
