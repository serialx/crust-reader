//! The picker runs on the application thread. Each card read sleeps that
//! thread until the SPI owner replies, leaving the render thread free to
//! draw progress. Never hold the SPI transaction lock across a callback.
use super::{FLASH, Handle, update};
use crate::device::{hardware, protection, sync};
use core::{
    ffi::CStr,
    future::Future,
    pin::pin,
    task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};
use crust_flash::{
    Error,
    update::{Device, UpdateError},
};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex, once_lock::OnceLock,
};
use embedded_io_async::{ErrorKind, ErrorType, Read};
use esp_radio_rtos_driver::semaphore::SemaphoreHandle;

type Progress = unsafe extern "C" fn(usize, usize, Handle);

/// One update job on one application thread. The semaphore has static
/// lifetime. Coalesced or late wakes merely cause another poll.
fn wait<T>(future: impl Future<Output = T>) -> T {
    static READY: OnceLock<SemaphoreHandle> = OnceLock::new();
    fn wake(_: *const ()) {
        READY.try_get().unwrap().give();
    }
    static TABLE: RawWakerVTable = RawWakerVTable::new(
        |_| RawWaker::new(core::ptr::null(), &TABLE),
        wake,
        wake,
        |_| {},
    );
    let ready = READY.get_or_init(sync::binary);
    // SAFETY: every clone uses the same permanent, thread-safe semaphore.
    // No operation dereferences the data pointer or owns resources.
    let waker = unsafe { Waker::new(core::ptr::null(), &TABLE) };
    let mut cx = Context::from_waker(&waker);
    let mut job = pin!(future);
    loop {
        match job.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => assert!(ready.take(None)),
        }
    }
}

impl ErrorType for hardware::CardReader {
    type Error = ErrorKind;
}
impl Read for hardware::CardReader {
    async fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Self::Error> {
        let count = self.receive(bytes).ok_or(ErrorKind::Other)?;
        if count > 0 {
            protection::frame_completed();
        }
        Ok(count)
    }
}

// Same results as the application flash job. A null progress callback
// is the preflight only. Installation reopens and checks the whole file.
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_update_from_card(
    path: *const u8,
    progress: Option<Progress>,
    owner: Handle,
) -> u32 {
    if cfg!(feature = "picco") {
        return 4;
    }
    static BLOCK: Mutex<CriticalSectionRawMutex, [u8; update::BLOCK]> =
        Mutex::new([0; update::BLOCK]);
    // SAFETY: the picker lends its NUL-terminated path until this call returns.
    let path = unsafe { CStr::from_ptr(path.cast()) };
    let Some(mut file) = hardware::CardReader::open(path) else {
        return 1;
    };
    let size = file.size();
    if size < 65536 {
        return 2;
    }
    if size > update::SLOT_SIZE {
        return 3;
    }
    let Some(mut flash) = FLASH.try_get().and_then(|f| f.try_lock().ok()) else {
        return 4;
    };
    let Ok(mut buffer) = BLOCK.try_lock() else {
        return 4;
    };
    let result = match progress {
        None => wait(update::validate(
            flash.target(),
            &mut file,
            size,
            &mut buffer,
        )),
        Some(report) => wait(update::install(
            &mut *flash,
            &mut file,
            size,
            &mut buffer,
            |done| {
                // SAFETY: invoked synchronously on the screen's own thread,
                // before the original caller releases the owner.
                unsafe { report(done, size, owner) };
            },
        ))
        .map(|_| ()),
    };
    match result {
        Ok(()) => 0,
        Err(UpdateError::Image(Error::Chip)) => 8,
        Err(UpdateError::Image(Error::Board)) => 9,
        Err(_) => 4,
    }
}
