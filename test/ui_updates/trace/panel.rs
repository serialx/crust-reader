// SAFETY(unsafe_code): Host copies only receipt metadata into the aligned
// completed bank. Native record identity gates all later visits to commands.
use super::*;
use xp_ui::scene::{Command, Rect};

pub type Use = Option<unsafe extern "C" fn()>;
pub struct Source {
    pub owner: Raw,
    pub replay: unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool,
}
pub enum First {
    Now,
}
pub enum Window {
    None,
}
pub struct Again;
pub struct Header {
    pub title: *const c_char,
    pub trailing: *const c_char,
}
impl Header {
    pub fn titled(title: *const c_char) -> Self {
        Self {
            title,
            trailing: ptr::null(),
        }
    }
}
pub mod abi {
    pub struct Text;
    impl Text {
        pub fn from_bytes(_: &[u8]) -> Self {
            Self
        }
    }
}
pub enum Leaf {
    Header(Header),
    Footer {
        labels: [abi::Text; 4],
        mapped: bool,
    },
    Nothing,
    Label,
}
impl Leaf {
    pub fn label(p: *const c_char) -> Option<Self> {
        (!p.is_null()).then_some(Self::Label)
    }
}
extern "C" {
    pub fn xp_native_sleep_displayed() -> *const c_void;
    fn xp_native_simple_current(raw: Raw) -> bool;
    fn shown(canvas: Raw, record: Raw, count: u32);
    fn consume(canvas: Raw, commands: *const Command, n: u32);
}
pub fn log_bar(args: core::fmt::Arguments<'_>) {
    use std::io::Write;
    let mut buf = [0; 128];
    let mut dst = &mut buf[..127];
    dst.write_fmt(args).unwrap();
    unsafe {
        borrowed(c"bar".as_ptr(), 0, buf.as_ptr().cast());
    }
}

pub mod shown_list {
    use super::*;
    pub trait Describe {
        unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf>;
    }
    pub struct Receipt(u32);
    impl Receipt {
        pub fn outside(&self) -> u32 {
            self.0
        }
    }
    pub struct Slot {
        pub receipt: Receipt,
    }
    pub struct ShownList {
        pub slot: Slot,
        n: u16,
    }
    impl ShownList {
        pub fn commands(&self) -> u16 {
            self.n
        }
    }
    pub struct Update(u16);
    impl Update {
        pub fn progress(&mut self, r: Rect, previous: u32) -> bool {
            mark!(c"region", r.y, r.w, r.h);
            previous != 0
        }
        pub unsafe fn finish(self, p: *mut ShownList, source: Source, _: &str) {
            p.write(ShownList {
                slot: Slot {
                    receipt: Receipt(1),
                },
                n: self.0,
            });
            shown(source.owner, p.cast(), self.0.into());
        }
    }
    unsafe fn paint(cmd: &[Command], leaves: &mut impl Describe) {
        for c in cmd {
            if c.resource != 0 {
                let _ = leaves.leaf(c);
            }
        }
        consume(CANVAS.get(), cmd.as_ptr(), cmd.len() as u32);
    }
    pub unsafe fn install(
        _: &App,
        cmd: &[Command],
        leaves: &mut impl Describe,
        _: Option<()>,
        _: Window,
    ) -> Option<Update> {
        paint(cmd, leaves);
        (!scenario(b"no-list")).then_some(Update(cmd.len() as u16))
    }
    pub unsafe fn again(
        _: &App,
        cmd: &[Command],
        leaves: &mut impl Describe,
        _: &mut ShownList,
    ) -> Option<Again> {
        paint(cmd, leaves);
        Some(Again)
    }
    pub unsafe fn copy(
        _: &App,
        cmd: &[Command],
        leaves: &mut impl Describe,
        _: &ShownList,
        _: First,
        _: Raw,
    ) -> bool {
        paint(cmd, leaves);
        true
    }
    pub fn lend(_: Again, _: &ShownList, _: Use, _: Raw, _: Raw) -> bool {
        !scenario(b"visit-refused")
    }
    include!("current.rs");
}
