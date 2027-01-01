//! Adapt the synchronous release job to FLASH's async pull reader. A callback
//! lends one body block until the installer asks for more. The last read
//! cannot see EOF until the HTTP owner accepts the whole response.
extern crate alloc;
use super::super::sync;
use alloc::vec::Vec;
use crust_board::c3::FLASH;
use crust_flash::update;
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, once_lock::OnceLock, signal::Signal,
};
use embedded_io_async::{ErrorKind, ErrorType, Read};
use esp_radio_rtos_driver::semaphore::SemaphoreHandle as Sem;
use esp_sync::NonReentrantMutex as Mutex;

enum Input {
    Start(usize),
    Bytes { address: usize, len: usize },
    Eof,
    Abort,
}
#[derive(PartialEq, Clone, Copy)]
enum Reply {
    Ready,
    Installed,
    Failed,
}
static INPUT: Signal<CriticalSectionRawMutex, Input> = Signal::new();
static ANSWER: Mutex<Reply> = Mutex::new(Reply::Failed);
static DONE: OnceLock<Sem> = OnceLock::new();
fn send(input: Input) -> Reply {
    let done = DONE.get_or_init(sync::binary);
    INPUT.signal(input);
    assert!(done.take(None));
    ANSWER.with(|r| *r)
}
fn reply(answer: Reply) {
    ANSWER.with(|r| *r = answer);
    DONE.try_get().unwrap().give();
}

#[derive(Default)]
struct Source {
    address: usize,
    remaining: usize,
}
impl ErrorType for Source {
    type Error = ErrorKind;
}
impl Read for Source {
    async fn read(&mut self, out: &mut [u8]) -> Result<usize, Self::Error> {
        if out.is_empty() {
            return Ok(0);
        }
        while self.remaining == 0 {
            reply(Reply::Ready);
            match INPUT.wait().await {
                Input::Bytes { address, len } => {
                    self.address = address;
                    self.remaining = len;
                }
                Input::Eof => return Ok(0),
                Input::Abort | Input::Start(_) => return Err(ErrorKind::Other),
            }
        }
        let n = out.len().min(self.remaining);
        // SAFETY: board_release_write retains the current immutable chunk
        // until the next reply. n is within both its remainder and out.
        unsafe { core::ptr::copy_nonoverlapping(self.address as *const u8, out.as_mut_ptr(), n) };
        self.address += n;
        self.remaining -= n;
        Ok(n)
    }
}
async fn receive(size: usize) -> bool {
    let mut block = Vec::new();
    if block.try_reserve_exact(update::BLOCK).is_err() {
        super::http::memory_error();
        return false;
    }
    block.resize(update::BLOCK, 0);
    let Some(mut device) = FLASH.try_get().and_then(|f| f.try_lock().ok()) else {
        return false;
    };
    let buffer = block.as_mut_slice().try_into().unwrap();
    update::install(&mut *device, &mut Source::default(), size, buffer, |_| {})
        .await
        .is_ok()
}
#[embassy_executor::task]
pub(crate) async fn writer() {
    loop {
        let result = match INPUT.wait().await {
            Input::Start(size) => receive(size).await,
            _ => false,
        };
        reply(if result {
            Reply::Installed
        } else {
            Reply::Failed
        });
    }
}

#[unsafe(no_mangle)]
extern "C" fn board_release_begin(size: usize) -> bool {
    send(Input::Start(size)) == Reply::Ready
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_release_write(bytes: *const u8, len: usize) -> bool {
    // The shared OTA job has a single owner and lends the bytes to the
    // writer until send returns. A failed write already closed the source.
    let ready = send(Input::Bytes {
        address: bytes.addr(),
        len,
    }) == Reply::Ready;
    if ready {
        // The next read proves the installer consumed this whole block.
        super::super::protection::frame_completed();
    }
    ready
}
#[unsafe(no_mangle)]
extern "C" fn board_release_end(success: bool) -> bool {
    send(if success { Input::Eof } else { Input::Abort }) == Reply::Installed
}
