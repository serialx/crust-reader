// SAFETY(unsafe_code): HAL constructs each stationary file in a borrowed slot. All reads and writes are synchronous.
use super::{CStr, Error, Result, Size};
use crate::{
    bitmap::{diagnostic, xp_native_bitmap_close, xp_native_bitmap_open, Hal, Slot},
    font_sd::xp_native_sd_handle_init,
    hal::sd,
    library::card::Block,
};
use core::mem::MaybeUninit;
use xp_core::gif::bmp::bmp_header;

const PIXELS: &CStr = c"/sleep.bmp.pxc.tmp";
const TEMP: &CStr = c"/sleep.bmp.tmp";
const DEST: &CStr = c"/sleep.bmp";

/// Both dimensions are positive after the signed 16-bit decoder probe.
/// Only a cover larger than the oriented screen can use crop mode.
pub(super) fn fit(image: &mut Size, sw: i32, sh: i32, crop: bool) {
    let (w, h) = (image.width as f32, image.height as f32);
    if crop && (image.width > sw || image.height > sh) {
        let ratio = w / h;
        let screen = sw as f32 / sh as f32;
        if ratio > screen {
            image.crop_x = 1.0 - screen / ratio;
        } else {
            image.crop_y = 1.0 - ratio / screen;
        }
        image.width = sw;
        image.height = sh;
        return;
    }
    let scale = (sw as f32 / w).min(sh as f32 / h).min(1.0);
    image.width = ((w * scale) as i32).max(1).min(sw);
    image.height = ((h * scale) as i32).max(1).min(sh);
    image.x = (sw - image.width) / 2;
    image.y = (sh - image.height) / 2;
}

// Numbers continue the native bitmap diagnostics in Bitmap.cpp.
#[repr(u8)]
enum Failure {
    Previous = 8,
    Dimensions,
    Incomplete,
    RowBuffer,
    Header,
    Row,
    Close,
    Publish,
    CopyBuffer,
}

fn report(failure: Failure, row: u32) -> Error {
    diagnostic(failure as u8, row);
    Error::Io
}

// The HAL borrows the caller's slot until this guard destroys the file in place.
struct File<'a>(Hal, core::marker::PhantomData<&'a mut Slot>);
impl<'a> File<'a> {
    fn open(slot: &'a mut MaybeUninit<Slot>, path: &CStr) -> Result<Self> {
        let ptr = slot.as_mut_ptr();
        // SAFETY: Bitmap.cpp constructs a HalFile here and destroys it on failure.
        // On success the guard owns the only access until destruction.
        unsafe {
            if !xp_native_bitmap_open(ptr, c"BMP".as_ptr(), path.as_ptr()) {
                return Err(Error::Io);
            }
            Ok(Self(Hal::new(ptr.cast()), core::marker::PhantomData))
        }
    }
    fn create(slot: &'a mut MaybeUninit<Slot>, path: &CStr) -> Result<Self> {
        let ptr = slot.as_mut_ptr().cast();
        // SAFETY: the bitmap slot fits one aligned HalFile. Create borrows it
        // after construction and leaves a destructible file on either result.
        unsafe {
            xp_native_sd_handle_init(ptr);
            let file = Self(Hal::new(ptr.cast()), core::marker::PhantomData);
            sd::xp_web_sd_create(ptr, path.as_ptr(), c"BMP".as_ptr())
                .then_some(file)
                .ok_or(Error::Io)
        }
    }
    fn size(&mut self) -> usize {
        // SAFETY: this is a constructed file until Drop.
        unsafe { sd::xp_web_sd_size(self.0.raw().cast()) }
    }
    fn close(&mut self) -> bool {
        // SAFETY: close leaves the wrapper alive for Drop after replacement.
        unsafe { sd::xp_web_sd_close(self.0.raw().cast()) }
    }
}
impl Drop for File<'_> {
    fn drop(&mut self) {
        // SAFETY: each constructed file has one owner and never moves.
        unsafe { xp_native_bitmap_close(self.0.raw().cast()) }
    }
}

fn buffer(
    bytes: usize,
    failure: Failure,
    use_bytes: impl FnOnce(&mut [u8]) -> Result<()>,
) -> Result<()> {
    let Some(block) = Block::new(bytes) else {
        report(failure, 0);
        return Err(Error::Shortage);
    };
    // SAFETY: xp_card_zeroed owns exactly these initialized bytes, lent
    // exclusively for this call. Block drops the matching array afterwards.
    use_bytes(unsafe { core::slice::from_raw_parts_mut(block.as_ptr(), bytes) })
}

pub(super) fn copy(source: &CStr, dest: &CStr, temp: &CStr) -> Result<()> {
    buffer(2048, Failure::CopyBuffer, |bytes| {
        let mut input = MaybeUninit::uninit();
        let mut input = File::open(&mut input, source)?;
        let mut output = MaybeUninit::uninit();
        let mut output = File::create(&mut output, temp)?;
        let complete = loop {
            let count = input.0.read_signed(bytes);
            if count <= 0 {
                break count == 0;
            }
            if !output.0.write(&bytes[..count as usize]) {
                break false;
            }
        };
        // Copy has always ignored the close result. Conversion checks it.
        output.close();
        if complete && sd::replace(temp, dest) {
            return Ok(());
        }
        sd::remove(temp);
        Err(Error::Io)
    })
}

pub(super) fn convert(decode: impl FnOnce() -> Result<Size>) -> Result<()> {
    if sd::exists(PIXELS) && !sd::remove(PIXELS) {
        return Err(report(Failure::Previous, 0));
    }
    let mut keep = false;
    let result = decode().and_then(|size| publish(size, &mut keep));
    sd::remove(PIXELS);
    if !keep {
        sd::remove(TEMP);
    }
    result
}

fn publish(size: Size, keep: &mut bool) -> Result<()> {
    let mut input = MaybeUninit::uninit();
    let mut input = File::open(&mut input, PIXELS)?;
    let mut w = [0; 2];
    let mut h = [0; 2];
    if input.0.read_signed(&mut w) != 2
        || input.0.read_signed(&mut h) != 2
        || i32::from(u16::from_le_bytes(w)) != size.width
        || i32::from(u16::from_le_bytes(h)) != size.height
    {
        return Err(report(Failure::Dimensions, 0));
    }
    // Fit bounds the image to the panel. The PXC has no BMP row padding.
    let packed = (size.width as usize).div_ceil(4);
    if input.size() != 4 + packed * size.height as usize {
        return Err(report(Failure::Incomplete, 0));
    }
    buffer(packed.next_multiple_of(4), Failure::RowBuffer, |row| {
        let mut output = MaybeUninit::uninit();
        let mut output = File::create(&mut output, TEMP)?;
        let mut header = [0; 70];
        bmp_header(size.width as u32, -size.height, 2, &mut header);
        if !output.0.write(&header[..54]) || !output.0.write(&header[54..]) {
            return Err(report(Failure::Header, 0));
        }
        for y in 0..size.height {
            if input.0.read_signed(&mut row[..packed]) != packed as i32 || !output.0.write(row) {
                return Err(report(Failure::Row, y as u32));
            }
        }
        if !output.close() {
            return Err(report(Failure::Close, 0));
        }
        if !sd::replace(TEMP, DEST) {
            // Failed FAT replacement may need the complete BMP for recovery.
            *keep = true;
            return Err(report(Failure::Publish, 0));
        }
        Ok(())
    })
}
