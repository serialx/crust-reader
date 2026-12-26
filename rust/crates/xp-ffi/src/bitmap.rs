//! BMP files for the Rust screens, and the entries of the C++ `Bitmap` shell.
//! See lib/GfxRenderer/Bitmap.cpp for the file calls behind `Hal`.
use core::ffi::{c_char, c_void, CStr};
use xp_core::image::bmp::{convert, Log};
pub(crate) use xp_core::image::bmp::{Reader, Result};

type Raw = *mut c_void;

extern "C" {
    pub(crate) fn xp_native_bitmap_open(
        slot: *mut Slot,
        module: *const c_char,
        path: *const c_char,
    ) -> bool;
    pub(crate) fn xp_native_bitmap_close(slot: *mut Slot);
    fn xp_native_bitmap_is_open(file: Raw) -> bool;
    fn xp_native_bitmap_seek(file: Raw, at: u64) -> bool;
    fn xp_native_bitmap_skip(file: Raw, bytes: u32);
    fn xp_native_bitmap_byte(file: Raw) -> i32;
    fn xp_native_bitmap_read(file: Raw, dest: *mut u8, bytes: usize) -> i32;
    fn xp_native_bitmap_write(file: Raw, bytes: *const u8, count: usize) -> usize;
    fn xp_native_bitmap_size(file: Raw) -> u64;
    fn xp_native_bitmap_log(event: u8, value: u32);
    fn xp_native_bitmap_levels() -> *const [u8; 4];
}

/// Gray levels of this panel, set once at start.
pub(crate) fn panel_levels() -> [u8; 4] {
    unsafe { *xp_native_bitmap_levels() }
}

/// One live `HalFile` that somebody else owns.
pub(crate) struct Hal(Raw);

pub(crate) fn diagnostic(event: u8, value: u32) {
    // SAFETY: the bitmap logger consumes only integers.
    unsafe { xp_native_bitmap_log(event, value) }
}

impl Hal {
    pub(crate) fn raw(&mut self) -> Raw {
        self.0
    }

    pub(crate) fn read_signed(&mut self, dest: &mut [u8]) -> i32 {
        // SAFETY: the live file fills at most the borrowed slice.
        unsafe { xp_native_bitmap_read(self.0, dest.as_mut_ptr(), dest.len()) }
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) -> bool {
        // SAFETY: the live file synchronously borrows the entire slice.
        unsafe { xp_native_bitmap_write(self.0, bytes.as_ptr(), bytes.len()) == bytes.len() }
    }

    /// # Safety
    /// `file` is a constructed `HalFile` that outlives this value, and no
    /// other code uses it during a call.
    pub(crate) unsafe fn new(file: Raw) -> Self {
        Self(file)
    }
}

impl xp_core::image::bmp::File for Hal {
    fn is_open(&mut self) -> bool {
        unsafe { xp_native_bitmap_is_open(self.0) }
    }
    fn seek(&mut self, at: u64) -> bool {
        unsafe { xp_native_bitmap_seek(self.0, at) }
    }
    fn skip(&mut self, bytes: u32) {
        unsafe { xp_native_bitmap_skip(self.0, bytes) }
    }
    fn byte(&mut self) -> Option<u8> {
        unsafe { xp_native_bitmap_byte(self.0) }.try_into().ok()
    }
    fn read(&mut self, dest: &mut [u8]) -> usize {
        self.read_signed(dest).max(0) as usize
    }
    fn size(&mut self) -> u64 {
        unsafe { xp_native_bitmap_size(self.0) }
    }
    fn log(&mut self, event: Log, value: u32) {
        diagnostic(event as u8, value)
    }
}

/// Room for one `HalFile`; Bitmap.cpp checks its size.
#[repr(C)]
pub(crate) struct Slot([usize; if cfg!(target_os = "none") { 3 } else { 40 }]);

/// A BMP with its own file handle. It opens in place, so the owner chooses the
/// block and there is no second allocation.
pub(crate) struct OpenBitmap {
    file: Slot,
    pub(crate) reader: Reader,
}

impl OpenBitmap {
    /// Construct the handle and open the file for reading.
    /// # Safety
    /// `slot` is writable. On true the value there is initialised; on false
    /// nothing in it needs a drop.
    pub(crate) unsafe fn open(
        slot: *mut Self,
        module: &CStr,
        path: *const u8,
        dithering: bool,
        panel: Option<[u8; 4]>,
    ) -> bool {
        (&raw mut (*slot).reader).write(Reader::new(dithering, panel));
        xp_native_bitmap_open(&raw mut (*slot).file, module.as_ptr(), path.cast())
    }

    pub(crate) fn split(&mut self) -> (&mut Reader, Hal) {
        (&mut self.reader, Hal((&raw mut self.file).cast()))
    }

    /// For a native painter: the file and the reader, borrowed for one call.
    #[cfg(not(feature = "band-only"))]
    pub(crate) fn lend(&mut self) -> (*mut Reader, Raw) {
        (&raw mut self.reader, (&raw mut self.file).cast())
    }

    pub(crate) fn parse(&mut self) -> Result {
        let (reader, mut file) = self.split();
        reader.parse(&mut file)
    }
}

impl Drop for OpenBitmap {
    fn drop(&mut self) {
        unsafe { xp_native_bitmap_close(&raw mut self.file) }
    }
}

struct Card(Hal, unsafe extern "C" fn(u32));

impl convert::Output for Card {
    fn write(&mut self, bytes: &[u8]) -> bool {
        self.0.write(bytes)
    }
    fn pause(&mut self) {
        unsafe { (self.1)(1) }
    }
}

/// Convert an open BMP for the portrait display. The caller closes both files.
pub(crate) fn convert(
    mut input: Hal,
    output: Hal,
    (width, height): (u16, u16),
    crop: bool,
    panel: Option<[u8; 4]>,
    delay: unsafe extern "C" fn(u32),
) -> bool {
    let target = convert::Target {
        width: width.into(),
        height: height.into(),
        crop,
        panel,
    };
    convert::convert(&mut input, &mut Card(output, delay), target)
}

fn code(result: Result) -> u8 {
    result.err().map_or(0, |e| e as u8)
}

/// GfxRenderer draws from a reader that a Rust screen opened and lends.
/// # Safety
/// `packed` holds `(width + 3) / 4` bytes and `row` holds `row_bytes`.
#[no_mangle]
unsafe extern "C" fn xp_bitmap_next_row(
    state: &mut Reader,
    file: Raw,
    packed: *mut u8,
    row: *mut u8,
) -> u8 {
    let packed = core::slice::from_raw_parts_mut(packed, state.packed_bytes());
    let row = core::slice::from_raw_parts_mut(row, state.file_bytes());
    code(state.next_row(&mut Hal(file), packed, row))
}

/// The rest of the reader for the C++ comparison in test/bmp_to_bmp.
#[cfg(feature = "app-test")]
mod test_support {
    use super::*;

    const _: () =
        assert!(size_of::<Reader>() <= 90 * size_of::<usize>() && align_of::<Reader>() <= 8);

    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_init(
        state: *mut Reader,
        dithering: bool,
        panel: *const [u8; 4],
    ) {
        state.write(Reader::new(dithering, panel.as_ref().copied()));
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_drop(state: *mut Reader) {
        state.drop_in_place();
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_parse(state: &mut Reader, file: Raw) -> u8 {
        code(state.parse(&mut Hal(file)))
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_dithering(
        state: &mut Reader,
        file: Raw,
        enabled: bool,
    ) -> u8 {
        code(state.set_dithering(&mut Hal(file), enabled))
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_gray_row(
        state: &mut Reader,
        file: Raw,
        y: i32,
        gray: *mut u8,
        row: *mut u8,
    ) -> u8 {
        let gray = core::slice::from_raw_parts_mut(gray, state.width.max(0) as usize);
        let row = core::slice::from_raw_parts_mut(row, state.file_bytes());
        code(state.gray_row(&mut Hal(file), y, gray, row))
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_seek_row(state: &mut Reader, file: Raw, row: i32) -> bool {
        state.seek_row(&mut Hal(file), row)
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_rewind(state: &mut Reader, file: Raw) -> u8 {
        code(state.rewind(&mut Hal(file)))
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_complete(state: &Reader, file: Raw) -> bool {
        state.complete(&mut Hal(file))
    }

    /// Null data is the pause between rows.
    type Write = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool;
    struct Sink(*mut c_void, Write);
    impl convert::Output for Sink {
        fn write(&mut self, bytes: &[u8]) -> bool {
            unsafe { (self.1)(self.0, bytes.as_ptr(), bytes.len()) }
        }
        fn pause(&mut self) {
            unsafe { (self.1)(self.0, core::ptr::null(), 0) };
        }
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_bitmap_convert(
        file: Raw,
        width: u32,
        height: u32,
        crop: bool,
        panel: *const [u8; 4],
        context: *mut c_void,
        write: Write,
    ) -> bool {
        let target = convert::Target {
            width,
            height,
            crop,
            panel: panel.as_ref().copied(),
        };
        convert::convert(&mut Hal(file), &mut Sink(context, write), target)
    }
}
