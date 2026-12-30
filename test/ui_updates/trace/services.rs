// SAFETY(unsafe_code): The public fixture and C strings outlive drive. All
// physical services complete synchronously. No file, socket or partition I/O.
use super::*;

thread_local! {
    pub static CASE: Cell<&'static [u8]>=const { Cell::new(b"") };
    pub static INPUT: Cell<&'static [u8]>=const { Cell::new(b"") };
    pub static CANVAS: Cell<Raw>=const { Cell::new(ptr::null_mut()) };
    pub static CLOCK: Cell<u32> = const { Cell::new(0) };
    static CALLBACK: Cell<u32> = const { Cell::new(0) };
    static DELETED: Cell<bool> = const { Cell::new(false) };
    static FILE: Cell<usize>=const {Cell::new(0)};
}
pub fn scenario(s: &[u8]) -> bool {
    CASE.get() == s
}
pub struct Buttons;
impl Buttons {
    pub fn input_snapshot(&self, input: &mut Input) {
        if scenario(b"back") && CALLBACK.get() == 2 {
            input.pressed = BACK;
        }
    }
}
pub fn transfer_home() -> bool {
    scenario(b"home") && CALLBACK.get() == 2
}
pub struct App {
    pub epub: Buttons,
    pub resources: Resources,
    pub runtime: &'static abi::Runtime,
}
pub struct Resources {
    pub refresh: fn(u8),
    pub font_owner: FontOwner,
}
pub struct FontOwner;
impl FontOwner {
    pub fn get(&self) -> Raw {
        ptr::null_mut()
    }
}
pub fn app() -> Option<&'static App> {
    static APP: App = App {
        runtime: &RUNTIME,
        epub: Buttons,
        resources: Resources {
            refresh: transfer,
            font_owner: FontOwner,
        },
    };
    Some(&APP)
}
impl App {
    pub fn poll_deferred(&self) {
        CALLBACK.set(CALLBACK.get() + 1);
    }
    pub fn go_home(&self, _: i32, _: bool) {
        mark!(c"home", 0, 0, 0);
    }
}
impl Resources {
    pub fn line_height(&self, _: i32) -> i32 {
        21
    }
}
fn transfer(kind: u8) {
    mark!(c"transfer", kind, 0, 0);
}
pub mod catalog {
    use super::*;
    pub struct Local {
        name: &'static CStr,
        pub vector: bool,
        pub loose: bool,
    }
    impl Local {
        pub fn name(&self) -> &CStr {
            self.name
        }
    }
    pub struct Installed;
    impl Installed {
        pub fn find(&self, name: &CStr) -> Option<&'static Local> {
            self.families().iter().find(|f| f.name() == name)
        }
        pub fn families(&self) -> &'static [Local] {
            const BITMAP: Local = Local {
                name: c"Installed",
                vector: false,
                loose: false,
            };
            const VECTOR: Local = Local {
                vector: true,
                ..BITMAP
            };
            const LOOSE: Local = Local {
                loose: true,
                ..VECTOR
            };
            const NEWER: Local = Local {
                name: c"Newer",
                ..BITMAP
            };
            match CASE.get() {
                b"ttf-folder" | b"ttf-update-all" => &[VECTOR, NEWER],
                b"ttf-loose" => &[LOOSE],
                b"delete-loose" if DELETED.get() => &[LOOSE],
                _ if DELETED.get() => &[],
                _ => &[
                    BITMAP,
                    Local {
                        name: c"Partial",
                        ..BITMAP
                    },
                    NEWER,
                ],
            }
        }
    }
    pub fn catalog(_: Raw) -> Installed {
        Installed
    }
    pub mod shell {
        pub fn update_window(r: xp_ui::scene::Rect) {
            mark!(c"window", r.y, r.w, r.h);
        }
    }
}
pub mod settings {
    pub struct NativeHost {
        pub app: &'static super::App,
    }
    impl NativeHost {
        pub fn translate(&self, id: u16) -> &'static std::ffi::CStr {
            let i = crate::labels::IDS.iter().position(|x| *x == id).unwrap();
            unsafe { std::ffi::CStr::from_ptr(crate::translation(i)) }
        }
        pub fn width(&self, s: &std::ffi::CStr, _: i32, _: u8) -> i32 {
            mark!(c"measure", s.to_bytes().len(), 0, 0);
            s.to_bytes().len() as i32 * 9
        }
        pub fn height(&self, s: &std::ffi::CStr, _: i32, _: u8, n: u8, w: i16) -> i32 {
            mark!(c"measure", s.to_bytes().len(), n, w);
            21
        }
        pub fn line(&self, _: i32) -> i32 {
            21
        }
    }
}
pub mod jobs {
    pub unsafe fn xp_update_end_probe(_: super::Raw) {
        mark!(c"end-file", 0, 0, 0);
    }
}
pub use jobs::xp_update_end_probe;
#[repr(C)]
struct Source(
    Raw,
    unsafe extern "C" fn(Raw, usize, *mut u8, usize) -> bool,
    usize,
);
unsafe extern "C" fn read(_: Raw, off: usize, out: *mut u8, n: usize) -> bool {
    let Some(b) = INPUT.get().get(off..off + n) else {
        return false;
    };
    ptr::copy_nonoverlapping(b.as_ptr(), out, n);
    true
}
#[no_mangle]
unsafe extern "C" fn xp_update_open_manifest(_: Raw, _: Raw, p: *mut Source) -> bool {
    p.write(Source(ptr::null_mut(), read, INPUT.get().len()));
    !scenario(b"open-error")
}
#[no_mangle]
extern "C" fn xp_update_close_manifest(file: Raw, reader: Raw) {
    mark!(c"remove-tmp", !file.is_null(), !reader.is_null(), 0);
}
#[no_mangle]
extern "C" fn xp_update_url() -> *const c_char {
    c"https://example.org/fonts".as_ptr()
}
pub fn font_heap() -> bool {
    !scenario(b"heap-error")
}
pub fn font_get(s: &Screen, _: &[u8], path: &[u8], asset: bool) -> u32 {
    mark!(c"fetch", asset, path.len(), 0);
    if asset {
        // Two files in one family. The second begins just after a paint.
        let times: &[u32] = match CASE.get() {
            b"paced" if CALLBACK.get() == 0 => &[4999, 5000],
            b"paced" => &[5001, 9999, 10000],
            b"wrapped" => &[u32::MAX - 1000, 3998, 3999],
            b"back" | b"home" | b"failed" => &[6000, 6001],
            _ => &[],
        };
        if !times.is_empty() {
            for &ms in times {
                CLOCK.set(ms);
                let n = CALLBACK.get() + 1;
                s.pump(n, 100);
                assert_eq!(CALLBACK.get(), n);
                s.model
                    .with(|m| assert_eq!((m.state.processed, m.state.total), (n, 100)));
                mark!(c"block", n, ms, s.cancel.get());
                if s.cancel.get() {
                    return 3;
                }
            }
            return u32::from(scenario(b"failed"));
        }
        s.progress(10, 100);
        if scenario(b"progress-replay") {
            s.replay();
        }
        if scenario(b"get-error") {
            return 1;
        }
    } else if scenario(b"fetch-error") {
        return 1;
    }
    0
}
pub fn root(_: &CStr, fallback: bool) -> *const c_char {
    if !fallback && (scenario(b"ttf-loose") || DELETED.get()) {
        ptr::null()
    } else {
        c"/fonts".as_ptr()
    }
}
#[no_mangle]
extern "C" fn xp_update_directory(_: *const c_char, _: *const c_char) -> bool {
    !scenario(b"dir-error")
}
#[no_mangle]
unsafe extern "C" fn xp_update_filename(
    _: *const c_char,
    _: *const c_char,
    n: *const c_char,
    out: *mut c_char,
) {
    let text = CStr::from_ptr(n).to_bytes_with_nul();
    assert!(text.len() <= 128);
    ptr::copy_nonoverlapping(n, out, text.len());
}
#[no_mangle]
unsafe extern "C" fn xp_update_matches(path: *const c_char, _: u32) -> bool {
    !matches!(
        CStr::from_ptr(path).to_bytes(),
        b"missing.cpfont" | b"old.cpfont"
    )
}
#[no_mangle]
unsafe extern "C" fn xp_update_crc(_: *const c_char, out: *mut u32) -> bool {
    out.write(if scenario(b"crc-error") { 0 } else { 123 });
    !scenario(b"read-error")
}
#[no_mangle]
extern "C" fn xp_update_magic(_: *const c_char) -> bool {
    !scenario(b"magic-error")
}
pub fn delete_files(n: &CStr) -> bool {
    unsafe { borrowed(c"delete".as_ptr(), 0, n.as_ptr()) }
    let ok = !matches!(CASE.get(), b"delete-error" | b"delete-retry");
    DELETED.set(ok);
    ok
}
pub fn xp_update_cache_open(_: Raw) -> bool {
    !scenario(b"cache-error")
}
pub unsafe fn xp_update_cache_next(_: Raw, name: *mut c_char, cache: &mut bool) -> bool {
    let i = FILE.get();
    FILE.set(i + 1);
    *cache = i != 1;
    name.write((i + 1) as c_char);
    i < 3
}
pub unsafe fn xp_update_cache_remove(name: *const c_char) -> bool {
    mark!(c"remove-cache", *name, 0, 0);
    *name == 1
}
pub unsafe fn xp_update_cache_close(_: Raw, c: Raw, ok: u32, failed: u32) {
    cache_result(c, ok, failed);
}

impl Screen {
    pub fn wait(&self) {
        if matches!(
            CASE.get(),
            b"paced" | b"wrapped" | b"back" | b"home" | b"failed"
        ) {
            self.model
                .with(|m| mark!(c"wait", m.state.phase, m.state.processed, 0));
        }
        self.frame()
    }
    pub fn request(&self, now: bool) {
        mark!(c"request", now, 0, 0);
        if now {
            self.frame()
        }
    }
    pub fn refresh(&self) {
        mark!(c"refresh-fonts", 0, 0, 0);
    }
    pub fn suspend(&self, _: &CStr) {}
    pub fn release_caches(&self) {
        let _guard = self.app.render_lock();
        mark!(c"clear-fonts", 0, 0, 0);
    }
    pub fn translate(&self, id: u16) -> &'static CStr {
        match id {
            STR_MEMORY_ERROR => c"Out of memory",
            STR_INVALID_FONT_MANIFEST => c"Invalid manifest",
            STR_INVALID_FIRMWARE => c"Invalid firmware",
            STR_FIRMWARE_FILE_OPEN_FAILED => c"Cannot open firmware",
            STR_FIRMWARE_TOO_LARGE => c"Firmware too large",
            STR_FIRMWARE_TOO_SMALL => c"Firmware too small",
            STR_FIRMWARE_WRONG_DEVICE => c"Wrong device",
            STR_FIRMWARE_WRITE_FAILED => c"Write failed",
            _ => panic!("unexpected translation {id}"),
        }
    }
    pub fn check(&self) -> u32 {
        if scenario(b"check-error") {
            2
        } else {
            0
        }
    }
    pub fn newer(&self) -> bool {
        !scenario(b"current")
    }
    pub fn sizes(&self) -> (u32, u32) {
        (0, 100)
    }
    pub fn install_job(&self) -> u32 {
        for n in [15, 15, 80, 100] {
            self.progress(n, 100)
        }
        match CASE.get() {
            b"wrong-device" => 7,
            b"install-error" => 2,
            _ => 0,
        }
    }
    pub fn validate(&self, _: &Text) -> Result<u32, u16> {
        match CASE.get() {
            b"too-small" => Err(STR_FIRMWARE_TOO_SMALL),
            b"too-large" => Err(STR_FIRMWARE_TOO_LARGE),
            b"invalid" => Err(STR_INVALID_FIRMWARE),
            b"probe-error" => Err(STR_FIRMWARE_FILE_OPEN_FAILED),
            b"device-error" => Err(STR_FIRMWARE_WRONG_DEVICE),
            _ => Ok(100),
        }
    }
    pub fn write_job(&self, _: &Text) -> u32 {
        self.progress(48, 100);
        match CASE.get() {
            b"write-error" => 2,
            b"wrong-image" => 8,
            _ => 0,
        }
    }
    pub fn confirm(&self, id: u16, n: &[u8]) {
        mark!(c"confirm", id, n.len(), 0);
    }
    pub fn finish(&self) {}
    pub fn picker(&self) {}
    pub fn delay(&self, _: u32) {}
    pub fn restart(&self) {}
    pub fn log(&self, _: bool) {}
    pub fn leave(&self) {}
}
