// Exercise the production two-pass manifest reader without network or SD access.
#![allow(dead_code)]
#![feature(allocator_api)]
#[path = "../../rust/crates/xp-ffi/src/app/updates/bank.rs"]
mod bank;
#[path = "../../rust/crates/xp-ffi/src/app/updates/catalogue.rs"]
mod catalogue;
use catalogue::Catalogue;
use xp_ui::updates::state::font;
#[derive(Default)]
struct Content {
    catalogue: Catalogue,
}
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
        if REFUSE.get() {
            return Err(());
        }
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
    static REFUSE: Cell<bool>=const {Cell::new(false)};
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

fn main() {
    const VALID:&[u8]=br#"{"version":1,"baseUrl":"https://example.org/","scriptGroups":[{"tag":"Latn","label":"Latin"}],"families":[{"name":"A","scripts":["L\u0061tn"],"files":[{"name":"A.cpfont","size":45,"crc32":123}]},{"name":"B","files":[]}]}"#;
    let mut data_owner = Content::default();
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
        let canvas = ptr::from_mut(&mut data_owner).cast();
        // The allocator rejection is covered by the ordered trace. Reject
        // this run's base URL allocation through the host text double.
        REFUSE.set(oom);
        assert_eq!(unsafe { Screen { canvas }.read_manifest(&mut cat) }, want);
        assert!(CLOSED.get());
        if want.is_err() {
            continue;
        }
        let arena = &data_owner.catalogue;
        assert_eq!(cat.base.0, b"https://example.org/");
        assert_eq!((cat.count, cat.groups), (2, 1));
        assert_eq!(arena.name(arena.groups[0]), c"Latin");
        let f = arena.families[0];
        assert_eq!(arena.name(f.name), c"A");
        assert_eq!(
            (f.start, f.count, f.installed, f.update),
            (0, 1, false, false)
        );
        assert_eq!((arena.families[1].start, arena.families[1].count), (1, 0));
        let file = manifest::File::read(&arena.files, 0);
        assert_eq!((file.size, file.crc), (45, 123));
        assert_eq!(arena.name(file.name), c"A.cpfont");
    }
}
