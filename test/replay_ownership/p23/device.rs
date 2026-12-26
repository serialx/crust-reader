// The parent module of app/viewer/device/bands.rs over the scripted world.
use crate::app as application;
use crate::app::{abi, xp_core, xp_ui};
use boot::*;
use core::{
    cell::UnsafeCell,
    ffi::{c_char, c_void},
    mem::MaybeUninit,
    ptr,
};

type Raw = *mut c_void;
type Result<T> = core::result::Result<T, Error>;
pub use application::popup::Rect;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Error {
    Shortage,
    Io,
}
fn error(shortage: bool) -> Error {
    if shortage {
        Error::Shortage
    } else {
        Error::Io
    }
}

extern "C" {
    fn p23_note(text: *const c_char);
    fn p23_inverted() -> bool;
    fn p23_decode(path: *const u8, length: usize) -> u8;
    fn p23_gray(path: *const u8, length: usize) -> bool;
    fn p23_pack(path: *const u8, length: usize, shortage: *mut bool) -> Raw;
    fn p23_fill(page: Raw, path: *const u8, length: usize) -> u8;
    fn p23_generation(page: Raw) -> u32;
    fn p23_release(page: Raw);
    fn p23_refresh(kind: u8, mode: u8);
    fn p23_notice(text: *const u8, progress: i32);
    fn p23_diagnostic() -> bool;
}
macro_rules! note {
    ($($arg:tt)*) => {{
        let text = std::ffi::CString::new(format!($($arg)*)).unwrap();
        #[allow(unused_unsafe)]
        unsafe { p23_note(text.as_ptr()) }
    }};
}

const STR_LOADING_POPUP: u16 = 0;
const STR_FILE_OPEN_FAILED: u16 = 1;
const STR_INVALID_BMP_FILE: u16 = 2;
const STR_DONE: u16 = 3;
const STR_FAILED_LOWER: u16 = 4;
const STR_SET_SLEEP_COVER_CONFIRM: u16 = 5;
fn tr(id: u16) -> abi::Text {
    const LABELS: [&[u8]; 6] = [
        b"Loading\0",
        b"Open\0",
        b"Invalid\0",
        b"Done\0",
        b"Failed\0",
        b"Set?\0",
    ];
    let label = LABELS[id as usize];
    abi::Text::from_bytes(&label[..label.len() - 1])
}

mod boot {
    include!("boot.inc");
    #[derive(Default)]
    pub struct Gate(u8);
    impl Gate {
        pub fn publish(&mut self, _: bool) {
            self.0 = 0
        }
        pub fn reject_until_input(&mut self) {
            self.0 = 1
        }
        pub fn queue(&mut self) {
            self.0 = 2 * (self.0 != 0) as u8
        }
        pub fn retry_queued(&self) -> bool {
            self.0 == 2
        }
        pub fn failed(&self) -> bool {
            self.0 != 0
        }
    }
}

pub struct Text(Vec<u8>);
impl Text {
    fn new(path: &[u8]) -> Self {
        Self([path, b"\0"].concat())
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0[..self.0.len() - 1]
    }
    fn wire(&self) -> abi::Text {
        abi::Text::from_bytes(self.bytes())
    }
}
fn split(path: &[u8]) -> (&[u8], &[u8]) {
    let at = path.iter().rposition(|&b| b == b'/').unwrap();
    (&path[..at], &path[at + 1..])
}
struct Siblings;
impl Siblings {
    fn get(&self, index: i32) -> Option<&[u8]> {
        storage::NAMES.get(index as usize).copied()
    }
}
#[derive(Default)]
struct Model {
    gate: Gate,
    image: ImageState,
    retry: ImageRetry,
}
pub struct Visit {
    path: Text,
    siblings: Siblings,
    model: Model,
    displayed: i32,
    hints: u8,
}
impl Visit {
    fn enter(&mut self, _: &&Card, overlay: bool) {
        self.update_cover(overlay)
    }
    fn update_cover(&mut self, _: bool) {
        self.model.image.can_set_cover = 1;
    }
}
mod storage {
    pub const NAMES: [&[u8]; 4] = [b"a.jpg", b"b.bmp", b"c.png", b"d.bmp"];
    pub fn join(directory: &[u8], name: &[u8]) -> Option<super::Text> {
        Some(super::Text::new(&[directory, b"/", name].concat()))
    }
}
include!("visit.inc");

#[derive(Default)]
struct Card;
#[derive(PartialEq)]
enum Cover {
    Copy,
    Convert,
}
struct Writer;
impl Cover {
    fn for_image(path: &[u8], _: bool) -> Option<Self> {
        Some(if bmp(path) { Self::Copy } else { Self::Convert })
    }
    fn write(&self, path: &[u8], _: bool, _: &mut Writer) -> Result<()> {
        note!("save");
        match unsafe { p23_decode(path.as_ptr(), path.len()) } {
            0 => Ok(()),
            code => Err(error(code == 2)),
        }
    }
}

#[derive(Clone, Copy)]
enum Refresh {
    Fast,
    Half,
}
enum Kind {
    GrayBase = 2,
    AbsoluteBase,
    CopyLsb,
    CopyMsb,
    GrayDisplay,
    Cleanup,
}
fn refresh(mode: Refresh) {
    unsafe { p23_refresh(mode as u8, 0) }
}
fn operation(kind: Kind, mode: u8, _: u32) -> bool {
    unsafe { p23_refresh(kind as u8, mode) }
    true
}
fn release() {
    note!("fonts")
}
fn overlay() -> bool {
    false
}

enum Query {
    Inverted,
}
struct Epub;
impl Epub {
    fn query(&self, _: Query) -> u8 {
        unsafe { p23_inverted() }.into()
    }
}
struct Resources;
impl Resources {
    unsafe fn popup_draw(&self, text: abi::Text) -> Rect {
        p23_notice(text.data, i32::MIN);
        Rect::default()
    }
    unsafe fn popup_progress(&self, _: Rect, value: i32) {
        p23_notice(ptr::null(), value)
    }
}
struct Runtime {
    delay_ms: unsafe fn(u32),
}
struct App {
    epub: Epub,
    resources: Resources,
    runtime: Runtime,
}
fn app() -> &'static App {
    static APP: App = App {
        epub: Epub,
        resources: Resources,
        runtime: Runtime { delay_ms: |_| () },
    };
    &APP
}

#[derive(Clone)]
struct Size {
    gray: bool,
    absolute: bool,
    // Opened path. The native bitmap keeps its own file.
    path: Vec<u8>,
}
fn size() -> Size {
    Size {
        gray: false,
        absolute: false,
        path: Vec::new(),
    }
}
fn bmp(path: &[u8]) -> bool {
    path.ends_with(b".bmp")
}
fn probe(path: &[u8], _: bool) -> Result<Size> {
    note!("probe");
    let mut size = size();
    size.path = path.to_vec();
    size.gray = unsafe { p23_gray(path.as_ptr(), path.len()) };
    match unsafe { p23_decode(path.as_ptr(), path.len()) } {
        0 => Ok(size),
        code => Err(error(code == 2)),
    }
}
#[derive(Default)]
struct Bitmap(());
impl Bitmap {
    fn new() -> Self {
        Self::default()
    }
    unsafe fn open(&mut self, path: &[u8], size: &mut Size, dither: bool) -> u8 {
        note!("open {dither}");
        size.path = path.to_vec();
        size.gray = p23_gray(path.as_ptr(), path.len());
        // 0 open, 1 no file, 2 invalid, 3 shortage
        match p23_decode(path.as_ptr(), path.len()) {
            2 => 3,
            code => code,
        }
    }
    fn rewind(&mut self) -> bool {
        note!("rewind");
        true
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        note!("close")
    }
}
/// The interface of viewer/device/pages.rs over the scripted pages of Native.cpp.
mod pages {
    use super::{physical::GlyphTarget, *};
    pub extern "C" fn write(_: Raw, _: u32, _: *const u8, _: usize) -> bool {
        true
    }
    pub unsafe extern "C" fn logical(page: Raw, target: &GlyphTarget) -> bool {
        physical::raster(page, target)
    }
    pub unsafe extern "C" fn release(page: Raw) {
        p23_release(page)
    }
    pub struct Owned(pub Raw);
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe { release(self.0) }
        }
    }
    impl Owned {
        pub fn raw(&self) -> Raw {
            self.0
        }
        pub fn decoder(&mut self) -> Raw {
            self.0
        }
        pub fn generation(&self) -> u32 {
            unsafe { p23_generation(self.0) }
        }
        pub unsafe fn paint(&self, band: &GlyphTarget) -> bool {
            logical(self.0, band)
        }
    }
    pub fn empty(size: &Size) -> Result<Owned> {
        let mut shortage = false;
        let page = unsafe { p23_pack(size.path.as_ptr(), size.path.len(), &mut shortage) };
        if page.is_null() {
            return Err(error(shortage));
        }
        Ok(Owned(page))
    }
    pub fn bitmap(_: &mut Bitmap, size: &Size, _: bool) -> Result<Owned> {
        let page = empty(size)?;
        match unsafe { p23_fill(page.0, size.path.as_ptr(), size.path.len()) } {
            0 => Ok(page),
            code => Err(error(code == 2)),
        }
    }
    #[repr(C)]
    struct Hints {
        page: Raw,
        stride: i32,
        height: i32,
        flags: u8,
        mono: bool,
        absolute: bool,
    }
    pub fn hints(page: &mut Owned, flags: u8, mono: bool) -> bool {
        let page = page.0;
        unsafe {
            bands::prepare(
                bands::Prepare::Capture,
                bands::raw(&mut Hints {
                    page,
                    stride: 99,
                    height: 528,
                    flags,
                    mono,
                    absolute: false,
                }),
            )
        }
    }
}
mod images {
    use super::*;
    pub unsafe fn viewer(
        path: &[u8],
        _: &mut Size,
        out: ViewerOutput,
    ) -> core::result::Result<(), bool> {
        let ViewerOutput::Packed(page, _) = out;
        match p23_fill(page, path.as_ptr(), path.len()) {
            0 => Ok(()),
            code => Err(code == 2),
        }
    }
}
enum ViewerOutput {
    Packed(
        Raw,
        unsafe extern "C" fn(Raw, u32, *const u8, usize) -> bool,
    ),
}

mod diagnostic {
    pub(super) fn confirmation(path: &[u8], selection: u8) -> Option<composed::Composed> {
        unsafe {
            let frame = crate::app::dialog::replay::frame::viewer(
                tr(STR_SET_SLEEP_COVER_CONFIRM).data,
                split(path).1.as_ptr(),
                selection,
            );
            composed::Composed::adopt(frame)
        }
    }
    use super::*;
    // The real one records a text scene. The bands get their rows from native code either way.
    pub(super) fn paint(id: u16, flags: u8, loan: bands::Loan) -> bool {
        note!("diagnostic {id} {flags}");
        unsafe {
            p23_diagnostic() && bands::diagnostic(loan, &Default::default(), &Default::default())
        }
    }
}

pub struct Screen {
    record: UnsafeCell<bands::Record>,
}
impl Screen {
    fn log(&self, _: &[u8]) {}
}
pub struct Session {
    screen: Box<Screen>,
    visit: Visit,
}
impl Session {
    pub unsafe fn new() -> Box<Self> {
        let mut record = Box::new(MaybeUninit::<Screen>::uninit());
        bands::Record::init(record.as_mut_ptr().cast());
        let mut model = Model::default();
        model.image.count = storage::NAMES.len() as i32;
        model.image.can_set_cover = 1;
        model.retry.index = -1;
        Box::new(Self {
            screen: Box::from_raw(Box::into_raw(record).cast()),
            visit: Visit {
                path: storage::join(b"", storage::NAMES[0]).unwrap(),
                siblings: Siblings,
                model,
                displayed: -1,
                hints: 0,
            },
        })
    }
    pub fn owner(&self) -> Raw {
        self.screen.record.get().cast()
    }
    pub fn step(&mut self, operation: u8, argument: i32) {
        let (screen, visit) = (&self.screen, &mut self.visit);
        match operation {
            0 => screen.paint(visit, None),
            1 | 2 => {
                visit.model.image.selected = argument;
                screen.select(visit, operation == 2)
            }
            3 => screen.leave(),
            4 => {
                visit.model.gate.queue();
                let ok = screen.retry_error(visit);
                note!("retry {ok}")
            }
            5 => screen.save_bands(visit, argument as u8),
            _ => unreachable!(),
        }
        let m = &self.visit.model;
        note!(
            "[{} displayed {} hints {} retry {} {} {} {}{}]",
            String::from_utf8_lossy(self.visit.path.bytes()),
            self.visit.displayed,
            self.visit.hints,
            m.retry.index,
            m.retry.current,
            m.retry.cover,
            m.retry.committed,
            if m.gate.failed() { " failed" } else { "" }
        );
    }
}
