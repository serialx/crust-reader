//! One store for Home, Library and both reader paths. All physical leaves are
//! synchronous and cannot enter Rust. Only Library borrows across calls, under
//! its existing activity resource guard until the next mutation.
extern crate alloc;
use super::*;
use alloc::vec::Vec;
use core::{cell::UnsafeCell, mem::MaybeUninit};

pub(crate) const LIMIT: usize = 10;
const PATH: &core::ffi::CStr = c"/.crosspoint/recent.json";
#[path = "recent_io.rs"]
mod io;
use io::Document;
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
            .map_err(|_| io::oom(size.saturating_add(1)))?;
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
        row.data.try_reserve_exact(n).map_err(|_| io::oom(n))?;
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
    let _lock = io::Lock::acquire();
    // SAFETY: The mutex excludes all other access to ROWS until f returns.
    unsafe { f(&mut *ROWS.0.get()) }
}
fn reserve(rows: &mut Vec<Row>, n: usize) -> Result<(), ()> {
    rows.try_reserve_exact(n)
        .map_err(|_| io::oom((rows.len() + n) * core::mem::size_of::<Row>()))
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
    io::loaded(n);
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
#[inline(never)]
fn save(rows: &[Row]) -> bool {
    Document::with(|doc| {
        // SAFETY: The String remains live and stationary while the wire codec borrows it.
        unsafe {
            let mut storage = MaybeUninit::uninit();
            let mut ops = MaybeUninit::uninit();
            wire::xp_store_output(
                storage.as_mut_ptr(),
                doc.raw(),
                io::xp_recent_append,
                ops.as_mut_ptr(),
            );
            let json = ops.assume_init_ref();
            emit(json, rows);
            doc.mkdir();
            if wire::xp_store_output_finish(json) && doc.write() {
                return true;
            }
            io::error(c"PERSIST", c"Failed to write /.crosspoint/recent.json", &[]);
            false
        }
    })
}
#[no_mangle]
pub extern "C" fn xp_recent_load() -> bool {
    with_rows(|rows| {
        Document::with(|doc| {
            if !io::exists(PATH) {
                return false;
            }
            let raw = doc.read();
            if raw.len == 0 {
                io::error(
                    c"PERSIST",
                    c"Failed to read /.crosspoint/recent.json (empty)",
                    &[],
                );
                return false;
            }
            // SAFETY: The live document pins raw until close. Both slots are writable.
            let mut storage = MaybeUninit::uninit();
            let mut ops = MaybeUninit::uninit();
            let error = unsafe {
                wire::xp_store_input(storage.as_mut_ptr(), PATH.as_ptr(), raw, ops.as_mut_ptr())
            };
            if error != 0 {
                let names = [
                    b"Ok".as_slice(),
                    b"EmptyInput",
                    b"IncompleteInput",
                    b"InvalidInput",
                    b"NoMemory",
                    b"TooDeep",
                ];
                io::error(
                    c"PERSIST",
                    c"JSON parse error in /.crosspoint/recent.json: ",
                    names.get(error as usize).copied().unwrap_or_default(),
                );
                return false;
            }
            // SAFETY: A successful input initialized both slots. Parse copies
            // the fields before the single close invalidates their views.
            let next = unsafe {
                let next = parse(ops.assume_init_ref());
                wire::xp_store_input_close(storage.as_mut_ptr());
                next
            };
            let Ok(next) = next else { return false };
            *rows = next;
            true
        })
    })
}
fn prune(rows: &mut Vec<Row>) -> bool {
    let before = rows.len();
    rows.retain(|r| core::ffi::CStr::from_bytes_until_nul(&r.data).is_ok_and(io::exists));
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
            io::error(c"RBS", c"Failed to persist removal of recent book: ", path)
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
                io::oom(n);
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
pub(crate) fn count() -> usize {
    with_rows(|rows| rows.len())
}
/// The caller holds the render lock over the file size lookup, as for xp_recent_at.
pub(crate) fn identity(index: usize) -> Option<(u64, *const u8)> {
    with_rows(|rows| {
        let row = rows.get(index)?;
        Some((xp_core::fnv1a64(row.get(0)), row.data.as_ptr()))
    })
}
/// Like identity, the field buffers remain valid until the next store edit.
pub(crate) fn row_fields(index: usize) -> Option<[Bytes; 4]> {
    with_rows(|rows| {
        let row = rows.get(index)?;
        Some(core::array::from_fn(|i| bytes(row.get(i))))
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
