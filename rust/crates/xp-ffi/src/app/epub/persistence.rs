use super::{abi::XpEpubLeaves, app_abi, book_owner::log, Text};
use core::{ffi::c_void, ptr};
use xp_ui::reader::{write_progress, ProgressStatus, ProgressWriter};

struct Progress<'a> {
    leaves: &'a XpEpubLeaves,
    bytes: &'a [u8],
    close: unsafe extern "C" fn(*mut c_void) -> u8,
    final_path: Text,
    temporary: Text,
    file: *mut c_void,
}
impl ProgressWriter for Progress<'_> {
    fn byte_count(&self) -> u32 {
        self.bytes.len() as u32
    }

    fn open_temp(&mut self) -> bool {
        // SAFETY: The temporary path and tag live through open on the active session.
        self.file = unsafe {
            (self.leaves.file_open_write)(
                self.temporary.wire(),
                app_abi::Text::from_terminated(c"PRG".to_bytes_with_nul()),
            )
        };
        !self.file.is_null()
    }

    fn write_temp(&mut self) -> u32 {
        // SAFETY: Open succeeded and bytes covers the requested count through this call.
        unsafe { (self.leaves.file_write)(self.file, self.bytes.as_ptr(), self.byte_count()) }
    }

    fn flush_temp(&mut self) {
        // SAFETY: Only the still-open temporary file reaches flush.
        unsafe { (self.leaves.file_flush)(self.file) };
    }

    fn close_temp(&mut self) {
        // SAFETY: This is the matching release for the file, cleared immediately below.
        unsafe { (self.close)(self.file) };
        self.file = ptr::null_mut();
    }

    fn remove_final(&mut self) {
        // SAFETY: The final path is still owned and the temporary handle is closed.
        unsafe { (self.leaves.path_remove)(self.final_path.wire()) };
    }

    fn rename_temp(&mut self) -> bool {
        // SAFETY: Both paths live through rename after the writer closes.
        unsafe { (self.leaves.path_rename)(self.temporary.wire(), self.final_path.wire()) != 0 }
    }
}

impl Drop for Progress<'_> {
    fn drop(&mut self) {
        if !self.file.is_null() {
            self.close_temp();
        }
    }
}

pub(super) fn save_progress(leaves: &XpEpubLeaves, cache: &[u8], bytes: &[u8]) -> bool {
    save_with_close(leaves, cache, bytes, leaves.file_close)
}

// XTC drops the temporary file directly. EPUB checks close before dropping it.
pub(super) fn save_with_close(
    leaves: &XpEpubLeaves,
    cache: &[u8],
    bytes: &[u8],
    release: unsafe extern "C" fn(*mut c_void) -> u8,
) -> bool {
    let mut progress = Progress {
        leaves,
        bytes,
        close: release,
        final_path: Text::default(),
        temporary: Text::default(),
        file: ptr::null_mut(),
    };
    if progress
        .final_path
        .assign_parts(&[cache, b"/progress.bin"])
        .is_err()
        || progress
            .temporary
            .assign_parts(&[cache, b"/progress.bin.tmp"])
            .is_err()
    {
        return false;
    }
    let (status, written) = write_progress(&mut progress);
    match status {
        ProgressStatus::Ok => return true,
        ProgressStatus::OpenFailed => log::with_tail(
            leaves,
            1,
            b"PRG",
            format_args!("Could not open temp progress file for write: "),
            &[progress.temporary.bytes()],
        ),
        ProgressStatus::ShortWrite => log::with_tail(
            leaves,
            1,
            b"PRG",
            format_args!("Short write saving progress to "),
            &[
                progress.temporary.bytes(),
                b": ",
                decimal(written, &mut [0; 10]),
                b"/",
                decimal(bytes.len() as u32, &mut [0; 10]),
                b" bytes",
            ],
        ),
        ProgressStatus::RenameFailed => log::with_tail(
            leaves,
            1,
            b"PRG",
            format_args!("Failed to rename temp progress into place: "),
            &[progress.final_path.bytes()],
        ),
        ProgressStatus::Invalid => log::with_tail(
            leaves,
            1,
            b"PRG",
            format_args!("Invalid progress write"),
            &[],
        ),
    }
    false
}
fn decimal(mut value: u32, out: &mut [u8; 10]) -> &[u8] {
    let mut start = out.len();
    loop {
        start -= 1;
        out[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &out[start..];
        }
    }
}

pub(super) fn read_file<T>(
    leaves: &XpEpubLeaves,
    path: &Text,
    consume: impl FnOnce(&[u8]) -> T,
) -> Option<T> {
    // Holds the native String in place until its borrowed bytes have been consumed.
    let mut storage = core::mem::MaybeUninit::<[usize; 6]>::uninit();
    let bytes = unsafe { (leaves.storage_read_file)(path.wire(), storage.as_mut_ptr().cast()) };
    let result = unsafe { bytes.bytes() }
        .filter(|bytes| !bytes.is_empty())
        .map(consume);
    unsafe { (leaves.storage_read_release)(storage.as_mut_ptr().cast()) };
    result
}

#[cfg(not(feature = "app-test"))]
pub(super) unsafe fn now(leaves: &XpEpubLeaves) -> i64 {
    unsafe { crate::hal::time::xp_hal_time_now((leaves.time_services)()) }
}
#[cfg(not(feature = "app-test"))]
pub(super) unsafe fn sync_time(leaves: &XpEpubLeaves, timeout: u32) -> bool {
    let sync = unsafe { (leaves.time_start_sync)() };
    unsafe { crate::hal::time::xp_hal_time_sync((leaves.time_services)(), &sync, timeout) }
}
#[cfg(feature = "app-test")]
pub(super) unsafe fn now(leaves: &XpEpubLeaves) -> i64 {
    unsafe { (leaves.trusted_now)() }
}
#[cfg(feature = "app-test")]
pub(super) unsafe fn sync_time(leaves: &XpEpubLeaves, timeout: u32) -> bool {
    unsafe { (leaves.trusted_sync)(timeout) != 0 }
}
