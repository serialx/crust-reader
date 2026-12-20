// Exercise the production two-pass manifest reader without network or SD access.
#![allow(dead_code)]
use std::{
    cell::Cell,
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::i18n::ids::{STR_INVALID_FONT_MANIFEST, STR_MEMORY_ERROR};
#[path = "../../rust/crates/xp-ffi/src/json.rs"]
mod json;
#[path = "../../rust/crates/xp-ffi/src/json_value.rs"]
mod json_value;
#[path = "../../rust/crates/xp-ffi/src/app/updates/manifest.rs"]
mod manifest;

type Raw = *mut c_void;
#[derive(Default)]
struct Text(Vec<u8>);
impl Text {
    fn read(n: usize, f: impl FnOnce(&mut [u8])) -> Result<Self, ()> {
        let mut b = vec![0; n];
        f(&mut b);
        Ok(Self(b))
    }
}
struct Screen {
    canvas: Raw,
}
impl Screen {
    fn lock(&self) {}
    fn translate(&self, id: u16) -> &'static CStr {
        match id {
            STR_MEMORY_ERROR => c"memory",
            STR_INVALID_FONT_MANIFEST => c"invalid",
            _ => panic!(),
        }
    }
}
mod jobs {
    pub unsafe fn xp_update_end_probe(_: super::Raw) {}
}

thread_local! {
    static FILE:Cell<&'static [u8]>=const {Cell::new(b"")};
    static CLOSED:Cell<bool>=const {Cell::new(false)};
}
unsafe extern "C" fn read(_: Raw, offset: usize, dest: *mut u8, n: usize) -> bool {
    if CLOSED.get() {
        return false;
    }
    let Some(data) = FILE.get().get(offset..offset + n) else {
        return false;
    };
    ptr::copy_nonoverlapping(data.as_ptr(), dest, n);
    true
}
#[repr(C)]
struct FixtureSource(
    Raw,
    unsafe extern "C" fn(Raw, usize, *mut u8, usize) -> bool,
    usize,
);
#[no_mangle]
unsafe extern "C" fn xp_update_open_manifest(_: Raw, _: Raw, s: *mut FixtureSource) -> bool {
    s.write(FixtureSource(ptr::null_mut(), read, FILE.get().len()));
    true
}
#[no_mangle]
unsafe extern "C" fn xp_update_close_manifest(_: Raw, _: Raw) {
    assert!(!CLOSED.replace(true));
}

#[derive(Default)]
struct Arena {
    strings: Vec<u8>,
    files: Vec<manifest::File>,
    groups: Vec<u32>,
    families: Vec<manifest::Family>,
}
#[repr(C)]
struct Loan(
    *mut u8,
    *mut manifest::File,
    *mut u32,
    *mut manifest::Family,
);
#[no_mangle]
unsafe extern "C" fn xp_update_allocate(
    p: Raw,
    b: usize,
    n: usize,
    g: usize,
    f: usize,
    out: *mut Loan,
) -> bool {
    let Some(a) = p.cast::<Arena>().as_mut() else {
        return false;
    };
    a.strings.resize(b, 0xff);
    a.files.resize(n, Default::default());
    a.groups.resize(g, 0);
    a.families.resize(f, Default::default());
    out.write(Loan(
        a.strings.as_mut_ptr(),
        a.files.as_mut_ptr(),
        a.groups.as_mut_ptr(),
        a.families.as_mut_ptr(),
    ));
    true
}
fn main() {
    const VALID:&[u8]=br#"{"version":1,"baseUrl":"https://example.org/","scriptGroups":[{"tag":"Latn","label":"Latin"}],"families":[{"name":"A","scripts":["L\u0061tn"],"files":[{"name":"A.cpfont","size":45,"crc32":123}]},{"name":"B","files":[]}]}"#;
    let mut arena = Arena::default();
    for (data, oom, want) in [
        (&b"{"[..], false, Err(c"invalid")),
        (
            br#"{"version":2}"#,
            false,
            Err(c"Unsupported manifest version"),
        ),
        (
            br#"{"version":1,"families":[{"files":[{"size":1}]}]}"#,
            false,
            Err(c"invalid"),
        ),
        (VALID, true, Err(c"memory")),
        (VALID, false, Ok(())),
    ] {
        FILE.set(data);
        CLOSED.set(false);
        let mut cat = manifest::Catalog::default();
        let canvas = if oom {
            ptr::null_mut()
        } else {
            ptr::from_mut(&mut arena).cast()
        };
        assert_eq!(unsafe { Screen { canvas }.read_manifest(&mut cat) }, want);
        assert!(CLOSED.get());
        if want.is_err() {
            continue;
        }
        assert_eq!(cat.base.0, b"https://example.org/");
        assert_eq!((cat.count, cat.groups), (2, 1));
        assert_eq!(unsafe { cat.loan.name(arena.groups[0]) }, c"Latin");
        let f = arena.families[0];
        assert_eq!(unsafe { cat.loan.name(f.name) }, c"A");
        assert_eq!(
            (f.start, f.count, f.installed, f.update),
            (0, 1, false, false)
        );
        assert_eq!((arena.families[1].start, arena.families[1].count), (1, 0));
        let file = arena.files[0];
        assert_eq!((file.size, file.crc), (45, 123));
        assert_eq!(unsafe { cat.loan.name(file.name) }, c"A.cpfont");
    }
}
