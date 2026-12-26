// SAFETY(unsafe_code): The host has one synchronous frame. The C++ sensor fakes share its event log.
use core::ptr;

extern "C" {
    fn event(step: u8) -> bool;
}

fn observe(step: u8) -> bool {
    // SAFETY: the driver records this byte and never retains a borrow.
    unsafe { event(step) }
}

struct Buffer;
impl Buffer {
    fn as_ptr(&self) -> *mut u8 {
        ptr::null_mut()
    }
}

const ROWS: usize = 19;
struct DisplaySource {
    struct_size: u32,
    ctx: *mut (),
    scratch: *mut u8,
    capacity: u32,
    rows: u16,
    width: u16,
    paint: Option<fn()>,
}

impl XpEpubLeaves {
    fn source(&self, source: *mut DisplaySource) -> bool {
        observe(if source.is_null() { b'D' } else { b'I' })
    }
}

struct Frame<'a> {
    leaves: &'a XpEpubLeaves,
    header: Option<&'a mut Header>,
}

impl Frame<'_> {
    fn raster(&self, _: *mut u8, _: usize, _: usize) -> bool {
        observe(b'R')
    }
    fn feed() {
        unreachable!()
    }
}

fn refused(_: &XpEpubLeaves, _: &[u8]) -> Option<()> {
    None
}

struct Layout {
    back: u8,
}
struct Title {
    layout: Layout,
}
struct Native(Title);
impl Native {
    fn prepare(&mut self, _: ()) -> Option<()> {
        self.0.layout.back = 48;
        observe(b'M').then_some(())
    }
}
fn xp_native_header_hit(width: u8) {
    assert_eq!(width, 48);
    observe(b'H');
}
struct Pixels;
impl Pixels {
    fn finish(&self) -> Option<()> {
        observe(b'P').then_some(())
    }
}

struct Owner;
impl Owner {
    fn publish_scene(&self) {
        observe(b'S');
    }
}
struct Drawing {
    owner: Owner,
}
enum Refresh {
    Fast,
}
struct Resources {
    refresh: fn(u8),
}

include!("transfer.rs");

unsafe fn present(frame: &mut Frame<'_>) -> Option<()> {
    let mut native = Native(Title {
        layout: Layout { back: 0 },
    });
    let theme = ();
    let layout_pixels = Pixels;
    include!("measured.rs");
    let scratch = Buffer;
    let drawing = Drawing { owner: Owner };
    let resources = Resources {
        refresh: |_| {
            observe(b'F');
        },
    };
    include!("commit.rs");
    Some(())
}

#[no_mangle]
unsafe extern "C" fn definition_page(clock: bool) -> bool {
    let leaves = XpEpubLeaves {
        status_facts: layout,
        render_margins: unused,
    };
    let mut header = Header {
        style: Style {
            clock,
            twelve_hour: false,
        },
        percent: 0,
        charging: false,
        clock: [0; 9],
        paints: 0,
    };
    let mut frame = Frame {
        leaves: &leaves,
        header: Some(&mut header),
    };
    // SAFETY: both fakes live until the synchronous transfer has returned.
    let ok = unsafe { present(&mut frame) }.is_some();
    assert_eq!(header.paints, usize::from(ok));
    ok
}
