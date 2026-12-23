// app::catalog::shell for the host differential: shell.rs's Download,
// Transfer and the fields and getters that transfer.rs and requests.rs use.
// physical.rs and transfer.rs compile unchanged.
use crate::app::resources::Text;
use core::cell::{Cell, RefCell, UnsafeCell};
use core::marker::PhantomData;
use xp_ui::catalog::state::State;

#[path = "../../rust/crates/xp-ffi/src/app/catalog/shell/physical.rs"]
mod physical;
#[path = "../../rust/crates/xp-ffi/src/app/catalog/shell/transfer.rs"]
mod transfer;
use physical::XP_CATALOG_PHYSICAL as PHYSICAL;

pub trait Screen {}

extern "C" {
    fn signIn(active: bool);
}

// shell.rs Download and from_code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Download {
    Ok = 0,
    HttpError = 1,
    FileError = 2,
    Aborted = 3,
    Unauthorized = 4,
    RequestTooLarge = 5,
}
impl Download {
    fn from_code(code: u32) -> Self {
        match code {
            0 => Self::Ok,
            2 => Self::FileError,
            3 => Self::Aborted,
            4 => Self::Unauthorized,
            5 => Self::RequestTooLarge,
            _ => Self::HttpError,
        }
    }
}

// shell.rs Transfer.
pub struct Transfer<'a> {
    pub url: &'a [u8],
    pub dest: &'a [u8],
    pub user: &'a [u8],
    pub password: &'a [u8],
    pub headers: &'a [(&'a [u8], &'a [u8])],
    pub post: Option<(&'a [u8], &'a [u8])>,
    pub disposition: Option<&'a mut Text>,
}

pub struct Model {
    pub state: State,
}
pub struct ModelCell(RefCell<Model>);
impl ModelCell {
    pub fn with<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }
}

// The fields and getters transfer.rs and requests.rs use, as in
// shell.rs. The status line is the shell's text, not credentials.
pub struct Shell<S: Screen> {
    model: ModelCell,
    cancel: UnsafeCell<bool>,
    last_status: Cell<i32>,
    status_value: Cell<i32>,
    last_redirected: Cell<bool>,
    status: RefCell<Text>,
    _screen: PhantomData<S>,
}
impl<S: Screen> Shell<S> {
    pub fn new() -> Self {
        Self {
            model: ModelCell(RefCell::new(Model {
                state: State::default(),
            })),
            cancel: UnsafeCell::new(false),
            last_status: Cell::new(0),
            status_value: Cell::new(0),
            last_redirected: Cell::new(false),
            status: RefCell::new(Text::default()),
            _screen: PhantomData,
        }
    }
    pub fn download(&self, transfer: Transfer<'_>) -> Download {
        transfer::run(self, transfer)
    }
    pub fn last_status(&self) -> i32 {
        self.last_status.get()
    }
    pub fn status_value(&self) -> i32 {
        self.status_value.get()
    }
    pub fn last_redirected(&self) -> bool {
        self.last_redirected.get()
    }
    pub fn cancel_requested(&self) -> bool {
        unsafe { core::ptr::read_volatile(self.cancel.get()) }
    }
    // requests::download_book reads the status line just before the
    // retry's sign-in and writes it back just after; the hooks tell the
    // fault sweep which faults land inside that sign-in.
    pub fn status(&self, out: &mut Text) -> bool {
        unsafe { signIn(true) };
        let line = self.status.borrow();
        Self::copy_status(out, line.bytes())
    }
    pub fn set_status(&self, text: &[u8]) -> bool {
        let mut line = self.status.borrow_mut();
        if line.bytes().is_empty() {
            // Fixture setup, before the retry begins.
            return line.assign(text).is_ok();
        }
        let copied = Self::copy_status(&mut line, text);
        unsafe { signIn(false) };
        copied
    }
    fn copy_status(line: &mut Text, text: &[u8]) -> bool {
        // Text in this fixture uses System. Exercise the fallible device
        // allocation (including the terminator) under the sweep allocator.
        Vec::<u8>::new().try_reserve_exact(text.len() + 1).is_ok() && line.assign(text).is_ok()
    }
    pub fn status_failed(&self) -> bool {
        false
    }
    pub fn status_is(&self, text: &[u8]) -> bool {
        self.status.borrow().bytes() == text
    }
    fn release_font_caches(&self) {}
    fn log_error(&self, _: &[u8]) {}
    fn progress(&self, _: usize, _: usize) {}
}

// shell.rs Writer, for the low-heap log line.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
}
impl<'a> Writer<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self { out, at: 0 }
    }
    fn bytes(&mut self, b: &[u8]) {
        let n = b.len().min(self.out.len() - self.at);
        self.out[self.at..self.at + n].copy_from_slice(&b[..n]);
        self.at += n;
    }
    fn number(&mut self, n: u32) {
        let mut digits = [0u8; 10];
        let mut i = digits.len();
        let mut n = n;
        loop {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.bytes(&digits[i..]);
    }
}
