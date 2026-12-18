//! One store for Home, Library and both reader paths. All physical leaves are
//! synchronous and cannot enter Rust. Only Library borrows across calls, under
//! its existing activity resource guard until the next mutation.
extern crate alloc;
use super::*;
use alloc::vec::Vec;
use core::{cell::UnsafeCell, mem::MaybeUninit};

pub(crate) const LIMIT: usize = 10;
const PATH: &core::ffi::CStr = c"/.crosspoint/recent.json";
#[repr(C)]
struct Storage {
    lock: unsafe extern "C" fn(bool),
    exists: unsafe extern "C" fn(*const u8) -> bool,
    read: unsafe extern "C" fn(*mut c_void) -> Bytes,
    init: unsafe extern "C" fn(*mut c_void),
    destroy: unsafe extern "C" fn(*mut c_void),
    append: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    mkdir: unsafe extern "C" fn(),
    write: unsafe extern "C" fn(*mut c_void) -> bool,
    log: unsafe extern "C" fn(u32, usize, Bytes),
}
extern "C" {
    static XP_RECENT_STORAGE: Storage;
}
#[repr(u32)]
enum Event {
    Loaded,
    Empty,
    Parse,
    Write,
    Remove,
    Allocation,
}
fn log(event: Event, n: usize, path: &[u8]) {
    unsafe { (XP_RECENT_STORAGE.log)(event as u32, n, bytes(path)) }
}
fn bytes(s: &[u8]) -> Bytes {
    Bytes {
        data: s.as_ptr(),
        len: s.len(),
    }
}
// ABI inputs are borrowed for the call. Empty spans may be null.
unsafe fn slice<'a>(b: Bytes) -> &'a [u8] {
    if b.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(b.data, b.len)
    }
}

// Pack four NUL-terminated fields in one allocation. Offsets preserve embedded
// NULs in byte identities and remain valid as rows move.
#[derive(Default)]
struct Row {
    data: Vec<u8>,
    ends: [usize; 4],
}
impl Row {
    fn get(&self, i: usize) -> &[u8] {
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.data[start..self.ends[i] - 1]
    }
    fn push(&mut self, i: usize, raw: &[u8]) -> Result<(), ()> {
        let start = self.data.len();
        let size = if matches!(i, 1 | 2) {
            xp_core::utf8::display_text_size(raw)
        } else {
            raw.len()
        };
        self.data
            .try_reserve_exact(size.saturating_add(1))
            .map_err(|_| log(Event::Allocation, size + 1, &[]))?;
        self.data.extend_from_slice(raw);
        if matches!(i, 1 | 2) && core::str::from_utf8(raw).is_err() {
            self.data.resize(start + size, 0);
            xp_core::utf8::repair_display_text(&mut self.data[start..], raw.len());
        }
        self.data.push(0);
        self.ends[i] = self.data.len();
        Ok(())
    }
    fn new(fields: [&[u8]; 4]) -> Result<Self, ()> {
        let mut row = Self::default();
        let n = fields.iter().fold(4usize, |n, s| n.saturating_add(s.len()));
        row.data
            .try_reserve_exact(n)
            .map_err(|_| log(Event::Allocation, n, &[]))?;
        for (i, value) in fields.into_iter().enumerate() {
            row.push(i, value)?;
        }
        Ok(row)
    }
}

struct Shared(UnsafeCell<Vec<Row>>);
// Only with_rows accesses ROWS, under the native mutex. No closure returns a
// Rust borrow. Native views require external exclusion of mutations.
unsafe impl Sync for Shared {}
static ROWS: Shared = Shared(UnsafeCell::new(Vec::new()));
fn with_rows<T>(f: impl FnOnce(&mut Vec<Row>) -> T) -> T {
    unsafe {
        (XP_RECENT_STORAGE.lock)(true);
        let result = f(&mut *ROWS.0.get());
        (XP_RECENT_STORAGE.lock)(false);
        result
    }
}
fn reserve(rows: &mut Vec<Row>, n: usize) -> Result<(), ()> {
    rows.try_reserve_exact(n).map_err(|_| {
        log(
            Event::Allocation,
            (rows.len() + n) * core::mem::size_of::<Row>(),
            &[],
        )
    })
}

unsafe fn parse(json: &JsonOps) -> Result<Vec<Row>, ()> {
    let root = collection(StoreKind::Recent);
    let n = (json.num(&root, JsonQuery::ArraySize, 0) as usize).min(LIMIT);
    let mut rows = Vec::new();
    reserve(&mut rows, n)?;
    for i in 0..n {
        let mut row = Row::default();
        for (j, key) in fields(StoreKind::Recent).iter().enumerate() {
            // The parser reuses its text buffer on the next query.
            row.push(j, slice(json.text(&root.field(i, key))))?;
        }
        rows.push(row);
    }
    log(Event::Loaded, n, &[]);
    Ok(rows)
}
unsafe fn emit(json: &JsonOps, rows: &[Row]) {
    let root = collection(StoreKind::Recent);
    json.put(&root, JsonWrite::Array, 0);
    for (i, row) in rows.iter().enumerate() {
        for (j, key) in fields(StoreKind::Recent).iter().enumerate() {
            (json.put)(
                json.ctx,
                &root.field(i, key),
                JsonWrite::String as u32,
                0,
                bytes(row.get(j)),
            );
        }
    }
}
fn file<T>(f: impl FnOnce(&Storage, *mut c_void) -> T) -> T {
    let mut storage = MaybeUninit::<[usize; 8]>::uninit();
    let p = storage.as_mut_ptr().cast();
    unsafe {
        let io = &XP_RECENT_STORAGE;
        (io.init)(p);
        let result = f(io, p);
        (io.destroy)(p);
        result
    }
}
#[inline(never)]
fn save(rows: &[Row]) -> bool {
    file(|io, p| unsafe {
        let mut storage = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        wire::xp_store_output(storage.as_mut_ptr(), p, io.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        emit(json, rows);
        (io.mkdir)();
        if wire::xp_store_output_finish(json) && (io.write)(p) {
            return true;
        }
        log(Event::Write, 0, &[]);
        false
    })
}
#[no_mangle]
pub extern "C" fn xp_recent_load() -> bool {
    with_rows(|rows| {
        file(|io, p| unsafe {
            if !(io.exists)(PATH.as_ptr().cast()) {
                return false;
            }
            let raw = (io.read)(p);
            if raw.len == 0 {
                log(Event::Empty, 0, &[]);
                return false;
            }
            let mut storage = MaybeUninit::uninit();
            let mut ops = MaybeUninit::uninit();
            let error =
                wire::xp_store_input(storage.as_mut_ptr(), PATH.as_ptr(), raw, ops.as_mut_ptr());
            if error != 0 {
                log(Event::Parse, error as usize, &[]);
                return false;
            }
            let next = parse(ops.assume_init_ref());
            wire::xp_store_input_close(storage.as_mut_ptr());
            let Ok(next) = next else { return false };
            *rows = next;
            true
        })
    })
}
fn prune(rows: &mut Vec<Row>) -> bool {
    let before = rows.len();
    rows.retain(|r| unsafe { (XP_RECENT_STORAGE.exists)(r.get(0).as_ptr()) });
    before != rows.len()
}
#[no_mangle]
pub extern "C" fn xp_recent_prune() -> bool {
    with_rows(prune)
}
#[no_mangle]
pub extern "C" fn xp_recent_save() -> bool {
    with_rows(|rows| save(rows))
}
fn find(rows: &[Row], path: &[u8]) -> Option<usize> {
    rows.iter().position(|r| r.get(0) == path)
}
pub(crate) fn add(fields: [&[u8]; 4]) {
    with_rows(|rows| {
        let Ok(row) = Row::new(fields) else { return };
        if rows.len() < LIMIT && reserve(rows, 1).is_err() {
            return;
        }
        prune(rows);
        if let Some(i) = find(rows, fields[0]) {
            rows.remove(i);
        }
        if rows.len() == LIMIT {
            rows.pop();
        }
        rows.insert(0, row);
        save(rows);
    })
}
pub(crate) fn update(fields: [&[u8]; 4]) {
    with_rows(|rows| {
        let Some(i) = find(rows, fields[0]) else {
            return;
        };
        let Ok(row) = Row::new(fields) else { return };
        rows[i] = row;
        save(rows);
    })
}
pub(crate) fn remove(path: &[u8]) -> bool {
    with_rows(|rows| {
        let Some(i) = find(rows, path) else {
            return false;
        };
        rows.remove(i);
        if !save(rows) {
            log(Event::Remove, 0, path)
        }
        true
    })
}
pub(crate) fn update_path(from: &[u8], to: &[u8], old: &[u8], new: &[u8]) {
    with_rows(|rows| {
        let Some(i) = find(rows, from) else { return };
        let row = &rows[i];
        let cover = row.get(3);
        let mut replacement = Vec::new();
        let cover = if !old.is_empty() && cover.starts_with(old) {
            let suffix = &cover[old.len()..];
            let n = new.len().saturating_add(suffix.len());
            if replacement.try_reserve_exact(n).is_err() {
                log(Event::Allocation, n, &[]);
                return;
            }
            replacement.extend_from_slice(new);
            replacement.extend_from_slice(suffix);
            &replacement[..]
        } else {
            cover
        };
        let Ok(next) = Row::new([to, row.get(1), row.get(2), cover]) else {
            return;
        };
        rows[i] = next;
        save(rows);
    })
}
pub(crate) fn visit(mut f: impl FnMut([Bytes; 4]) -> bool) {
    with_rows(|rows| {
        for row in rows {
            if !f(core::array::from_fn(|i| bytes(row.get(i)))) {
                break;
            }
        }
    })
}
/// # Safety
/// The four spans are readable through return and independent of live rows.
#[no_mangle]
pub unsafe extern "C" fn xp_recent_add(path: Bytes, title: Bytes, author: Bytes, cover: Bytes) {
    add([slice(path), slice(title), slice(author), slice(cover)])
}
/// # Safety
/// The path is readable through return and independent of live rows.
#[no_mangle]
pub unsafe extern "C" fn xp_recent_remove(path: Bytes) -> bool {
    remove(slice(path))
}
/// # Safety
/// A non-null output accepts four spans. The caller excludes mutations
/// until it has finished using all returned views.
#[no_mangle]
pub unsafe extern "C" fn xp_recent_at(index: usize, out: *mut Bytes) -> usize {
    with_rows(|rows| {
        if let Some(row) = rows.get(index) {
            if !out.is_null() {
                for i in 0..4 {
                    out.add(i).write(bytes(row.get(i)));
                }
            }
        }
        rows.len()
    })
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_read(json: &JsonOps) -> bool {
    let Ok(next) = parse(json) else { return false };
    with_rows(|rows| *rows = next);
    true
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_emit(json: &JsonOps) {
    with_rows(|rows| emit(json, rows));
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_update(
    path: Bytes,
    title: Bytes,
    author: Bytes,
    cover: Bytes,
) {
    update([slice(path), slice(title), slice(author), slice(cover)])
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_recent_move(from: Bytes, to: Bytes, old: Bytes, new: Bytes) {
    update_path(slice(from), slice(to), slice(old), slice(new))
}
