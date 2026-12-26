//! Library owns one open index and shares the offset and header leaves with Home.
#[cfg(not(feature = "app-test"))]
pub(super) mod session;
extern crate alloc;
use super::{abi, app, clippings_facade, home_library};
use crate::{
    library::builder::Stats,
    settings::{recent, Bytes},
};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr, slice};
use xp_core::library::{
    format::{Header, Record},
    reader::{self, Identity, Read},
    text,
};

#[repr(C)]
struct Storage {
    open: unsafe extern "C" fn(*mut c_void) -> bool,
    size: unsafe extern "C" fn(*const u8) -> u32,
    resize: Option<unsafe extern "C" fn(*mut c_void, usize) -> *mut u8>,
    sleep_image_changed: unsafe extern "C" fn(*const u8),
    cache_error: unsafe extern "C" fn(*const u8),
    finish_delete: unsafe extern "C" fn(*mut c_void, *const u8),
    lookup_oom: unsafe extern "C" fn(),
}
extern "C" {
    static XP_LIBRARY_STORAGE: Storage;
}

#[repr(C)]
#[derive(Default)]
struct Index {
    header: Header,
    file: *mut c_void,
    failed: bool,
}

#[cfg_attr(feature = "app-test", no_mangle)]
#[inline(never)]
unsafe extern "C" fn xp_library_list_open(
    index: &mut Index,
    file: *mut c_void,
    entry: bool,
    metadata: bool,
    rejection: &mut u8,
) -> bool {
    index.file = ptr::null_mut();
    *rejection = 0;
    let Some(app) = app() else { return false };
    if entry {
        if recent::xp_recent_prune() {
            recent::xp_recent_save();
        }
        if crate::library::builder::dirty() {
            return false;
        }
    }
    index.failed = false;
    if !unsafe { (XP_LIBRARY_STORAGE.open)(file) } {
        return false;
    }
    if !home_library::read_header(app.resources, file, &mut index.header, rejection)
        || (entry && index.header.metadata != u8::from(metadata))
    {
        return false;
    }
    index.file = file;
    true
}

#[no_mangle]
pub(super) extern "C" fn xp_library_rebuild(stats: &mut Stats, metadata: bool) -> bool {
    app().is_some() && crate::library::builder::rebuild(b"/\0", stats, metadata)
}

struct Reader<'a> {
    file: *mut c_void,
    failed: &'a mut bool,
    services: &'static abi::Resources,
    output: *mut c_void,
    len: usize,
    fixed: bool,
}
impl<'a> Reader<'a> {
    fn new(index: &'a mut Index, fixed: bool) -> Option<(&'a Header, Self)> {
        if index.file.is_null() {
            return None;
        }
        Some((
            &index.header,
            Self {
                file: index.file,
                failed: &mut index.failed,
                services: app()?.resources,
                output: ptr::null_mut(),
                len: 0,
                fixed,
            },
        ))
    }
    fn select(&mut self, output: *mut c_void) {
        self.output = output;
        self.len = 0;
    }
    // CLX1 fields fit in 255 bytes. Only a path appends, always
    // to a native string, never to fixed replay scratch.
    fn resize(&mut self, n: usize) -> *mut u8 {
        self.len = n;
        unsafe {
            #[cfg(not(feature = "app-test"))]
            {
                let out = &mut *self.output.cast::<super::resources::Text>();
                if let Some(p) = out.resize_terminated(n) {
                    return p;
                }
                *self.failed = true;
                return ptr::null_mut();
            }
            #[cfg(feature = "app-test")]
            if self.fixed {
                let p = self.output.cast::<u8>();
                *p.add(n) = 0;
                p
            } else {
                (XP_LIBRARY_STORAGE.resize.unwrap())(self.output, n)
            }
        }
    }
    fn record(&mut self, h: &Header, sort: u8, row: u16, r: &mut Record) -> bool {
        let ordinal = reader::ordinal(h, self, sort, row);
        reader::record(h, self, ordinal, r)
    }
}
impl Read for Reader<'_> {
    fn read(&mut self, at: u32, out: &mut [u8]) -> bool {
        let ok =
            unsafe { (self.services.library_row)(self.file, at, out.as_mut_ptr(), out.len()) != 0 };
        *self.failed |= !ok;
        ok
    }
    fn string(&mut self, at: u32, len: usize, append: bool) -> Option<u8> {
        let start = if append { self.len } else { 0 };
        let p = self.resize(start + len);
        if p.is_null() {
            return None;
        }
        let bytes = unsafe { slice::from_raw_parts_mut(p, start + len) };
        if (self.fixed || len != 0) && !self.read(at, &mut bytes[start..]) {
            return None;
        }
        Some(bytes.last().copied().unwrap_or(0))
    }
    fn append(&mut self, b: &[u8]) {
        let start = self.len;
        let p = self.resize(start + b.len());
        if p.is_null() {
            return;
        }
        unsafe { ptr::copy_nonoverlapping(b.as_ptr(), p.add(start), b.len()) };
    }
    fn fail(&mut self) {
        *self.failed = true;
    }
}

#[cfg_attr(feature = "app-test", no_mangle)]
#[inline(never)]
unsafe extern "C" fn xp_library_list_row(
    index: &mut Index,
    sort: u8,
    row: u16,
    op: u8,
    title: *mut c_void,
    author: *mut c_void,
    name: *mut c_void,
) -> u32 {
    const DISPLAY: u8 = 0;
    const REPLAY: u8 = 1;
    const PATH: u8 = 2;
    const INITIAL: u8 = 3;
    let Some((h, mut io)) = Reader::new(index, op == REPLAY) else {
        return 0;
    };
    let mut r = Record::default();
    if !io.record(h, sort, row, &mut r) {
        return 0;
    }
    match op {
        DISPLAY => {
            io.select(author);
            if !reader::blob(h, &mut io, &r, 0) {
                io.resize(0);
            }
            io.select(title);
            if !reader::blob(h, &mut io, &r, 1) || io.len == 0 {
                io.resize(0);
                reader::name(h, &mut io, &r, false);
            }
            if !name.is_null() {
                io.select(name);
                reader::name(h, &mut io, &r, false);
            }
            1
        }
        REPLAY => {
            io.select(name);
            if !reader::name(h, &mut io, &r, false) {
                return 0;
            }
            io.select(author);
            if !reader::blob(h, &mut io, &r, 0) {
                return 0;
            }
            io.select(title);
            reader::blob(h, &mut io, &r, 1) as u32
        }
        PATH => {
            io.select(title);
            reader::path(h, &mut io, &r) as u32
        }
        INITIAL => text::initial(&r.fold[..r.fold_len as usize]),
        _ => 0,
    }
}

#[cfg_attr(feature = "app-test", no_mangle)]
#[inline(never)]
unsafe extern "C" fn xp_library_list_filter(
    index: &mut Index,
    sort: u8,
    query: *mut u8,
    length: usize,
    matches: *mut u16,
    author: *mut c_void,
    replay: bool,
) -> i32 {
    let Some((h, mut io)) = Reader::new(index, replay) else {
        return -1;
    };
    let bytes = unsafe { slice::from_raw_parts_mut(query, length) };
    let n = text::fold(bytes);
    let needle = &bytes[..n];
    let mut count = 0;
    for row in 0..h.books {
        let mut r = Record::default();
        if !io.record(h, sort, row, &mut r) {
            if replay {
                return -1;
            }
            continue;
        }
        if !text::matches(&r.fold[..r.fold_len as usize], needle) {
            io.select(author);
            if !reader::blob(h, &mut io, &r, 0) {
                if replay {
                    return -1;
                }
                continue;
            }
            if io.len == 0 {
                continue;
            }
            let p = io.resize(io.len);
            if p.is_null() {
                return -1;
            }
            let bytes = unsafe { slice::from_raw_parts_mut(p, io.len) };
            let len = if replay {
                bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len())
            } else {
                bytes.len()
            };
            let n = text::fold(&mut bytes[..len]);
            if (replay && n == 0) || !text::matches(&bytes[..n], needle) {
                continue;
            }
        }
        unsafe { *matches.add(count) = row };
        count += 1;
    }
    count as i32
}

#[cfg_attr(feature = "app-test", no_mangle)]
#[inline(never)]
unsafe extern "C" fn xp_library_list_pins(
    index: &mut Index,
    rows: *mut u16,
    count: &mut u8,
) -> bool {
    let mut ids = [Identity { hash: 0, size: 0 }; recent::LIMIT];
    let n = unsafe { recent::xp_recent_at(0, ptr::null_mut()) }.min(ids.len());
    *count = n as u8;
    let rows = unsafe { slice::from_raw_parts_mut(rows, n) };
    rows.fill(u16::MAX);
    if n == 0 || index.file.is_null() {
        return true;
    }
    for (i, id) in ids[..n].iter_mut().enumerate() {
        let mut fields = [Bytes {
            data: ptr::null(),
            len: 0,
        }; 4];
        if unsafe { recent::xp_recent_at(i, fields.as_mut_ptr()) } <= i {
            return false;
        }
        let path = fields[0];
        id.hash = xp_core::fnv1a64(unsafe { slice::from_raw_parts(path.data, path.len) });
        id.size = unsafe { (XP_LIBRARY_STORAGE.size)(path.data) };
    }
    let Some((h, mut io)) = Reader::new(index, false) else {
        return false;
    };
    if h.books == 0 {
        return true;
    }
    // One 32-record scan buffer, released before the first paint.
    let mut chunk = Vec::new();
    if chunk.try_reserve_exact(4096).is_err() {
        unsafe { (XP_LIBRARY_STORAGE.lookup_oom)() };
        return false;
    }
    chunk.resize(4096, 0);
    reader::recent(h, &mut io, &ids[..n], rows, &mut chunk)
}

#[cfg_attr(feature = "app-test", no_mangle)]
#[inline(never)]
unsafe extern "C" fn xp_library_list_remove(
    path: abi::Text,
    owner: *mut c_void,
    cache: abi::Text,
) -> bool {
    let Some(bytes) = (unsafe { path.bytes() }) else {
        return false;
    };
    if owner.is_null() {
        return recent::remove(bytes);
    }
    let Some(app) = app() else { return false };
    let removed = unsafe { (app.epub.path_remove)(path) } != 0;
    let ok = removed && {
        unsafe {
            #[cfg(feature = "app-test")]
            (XP_LIBRARY_STORAGE.sleep_image_changed)(path.data);
            #[cfg(not(feature = "app-test"))]
            crate::library::cache::sleep_image_changed(bytes);
            if cache.len != 0
                && (app.resources.path_exists)(cache) != 0
                && (app.epub.path_remove_tree)(cache) == 0
            {
                (XP_LIBRARY_STORAGE.cache_error)(cache.data);
            }
        }
        clippings_facade::storage(|store| store.delete_for_path(bytes, b"epub")).unwrap_or(false)
    };
    #[cfg(not(feature = "app-test"))]
    unsafe {
        drop(core::mem::take(
            &mut *owner.cast::<super::resources::Text>(),
        ));
    }
    unsafe { (XP_LIBRARY_STORAGE.finish_delete)(owner, if ok { ptr::null() } else { path.data }) };
    // A confirmed delete always drops the recent row, even on SD failure.
    recent::remove(bytes);
    ok
}
