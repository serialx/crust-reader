//! Wi-Fi rows and persistence. File operations serialize separately so a reader
//! never waits for SD. Mutations release the row lock before requesting a save.
extern crate alloc;
#[path = "sleep_network.rs"]
mod sleep_network;
use super::*;
use alloc::vec::Vec;
use core::{cell::UnsafeCell, mem::MaybeUninit};
use xp_ui::network::{
    wifi_owner::{Credential, Credentials},
    wifi_resources::Error,
};

const LIMIT: usize = 8;
const MAX_PASSWORD: usize = 64;
type Codec = unsafe extern "C" fn(*mut u8, usize, *mut usize, *const u8, usize) -> i32;
#[repr(C)]
pub(super) struct Storage {
    lock: unsafe extern "C" fn(bool, bool),
    pub(super) init: unsafe extern "C" fn(*mut c_void),
    pub(super) destroy: unsafe extern "C" fn(*mut c_void),
    exists: unsafe extern "C" fn() -> bool,
    read: unsafe extern "C" fn(*mut c_void) -> Bytes,
    pub(super) mkdir: unsafe extern "C" fn(),
    pub(super) append: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    write: unsafe extern "C" fn(*mut c_void) -> bool,
    pub(super) key: unsafe extern "C" fn() -> *const u8,
    encode: Codec,
    pub(super) decode: Codec,
    log: unsafe extern "C" fn(u32, usize, usize),
}
extern "C" {
    pub(super) static XP_WIFI_STORAGE: Storage;
}
#[derive(Clone, Copy)]
enum Lock {
    Rows,
    File,
}
struct Guard(Lock);
impl Guard {
    fn acquire(lock: Lock) -> Self {
        unsafe { (XP_WIFI_STORAGE.lock)(matches!(lock, Lock::File), true) };
        Self(lock)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { (XP_WIFI_STORAGE.lock)(matches!(self.0, Lock::File), false) }
    }
}

struct State {
    rows: Vec<Credential>,
    last: Vec<u8>,
    #[cfg(feature = "app-test")]
    observer: Option<Observer>,
}
struct Shared(UnsafeCell<State>);
// Only with_rows dereferences the cell. Its synchronous closure cannot return a borrow.
unsafe impl Sync for Shared {}
static STATE: Shared = Shared(UnsafeCell::new(State {
    rows: Vec::new(),
    last: Vec::new(),
    #[cfg(feature = "app-test")]
    observer: None,
}));
fn with_rows<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let _guard = Guard::acquire(Lock::Rows);
    f(unsafe { &mut *STATE.0.get() })
}
fn bytes(s: &[u8]) -> Bytes {
    Bytes {
        data: s.as_ptr(),
        len: s.len(),
    }
}
unsafe fn slice<'a>(b: Bytes) -> &'a [u8] {
    if b.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(b.data, b.len)
    }
}
fn copy(s: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(s.len())
        .map_err(|_| Error::Allocation(s.len()))?;
    out.extend_from_slice(s);
    Ok(out)
}
impl State {
    fn find(&self, key: &[u8]) -> Option<usize> {
        self.rows.iter().position(|r| r.ssid == key)
    }
    fn add(&mut self, key: &[u8], pass: &[u8]) -> Result<(), Error> {
        if let Some(i) = self.find(key) {
            self.rows[i].password = copy(pass)?;
            log(Event::Updated, 0, 0);
        } else {
            if self.rows.len() >= LIMIT {
                log(Event::Full, LIMIT, 0);
                return Err(Error::Capacity);
            }
            self.rows
                .try_reserve_exact(1)
                .map_err(|_| Error::Capacity)?;
            self.rows.push(Credential {
                ssid: copy(key)?,
                password: copy(pass)?,
            });
            log(Event::Added, 0, 0);
        }
        Ok(())
    }
}
#[repr(u32)]
enum Event {
    Full = 9,
    Updated = 10,
    Added = 11,
    Removed = 12,
    Empty = 13,
    Parse = 14,
    Write = 15,
    Resave = 16,
    Query = 17,
    Decode = 18,
}
fn log(event: Event, a: usize, b: usize) {
    unsafe { (XP_WIFI_STORAGE.log)(event as u32, a, b) }
}
fn diagnostic(event: RowEvent, a: usize, b: usize) {
    unsafe { (XP_WIFI_STORAGE.log)(event as u32, a, b) }
}

pub(crate) struct Summary {
    pub ssid: Vec<u8>,
    pub has_password: bool,
    pub last_connected: bool,
}
pub(crate) fn summaries() -> Result<Vec<Summary>, Error> {
    with_rows(|s| {
        let mut out = Vec::new();
        out.try_reserve_exact(s.rows.len())
            .map_err(|_| Error::Capacity)?;
        for r in &s.rows {
            out.push(Summary {
                ssid: copy(&r.ssid)?,
                has_password: !r.password.is_empty(),
                last_connected: r.ssid == s.last,
            });
        }
        Ok(out)
    })
}
pub(crate) fn at(index: usize, password: bool) -> Option<Credential> {
    with_rows(|s| {
        let r = s.rows.get(index)?;
        Some(Credential {
            ssid: copy(&r.ssid).ok()?,
            password: if password {
                copy(&r.password).ok()?
            } else {
                Vec::new()
            },
        })
    })
}
pub(crate) fn add(key: &[u8], password: &[u8]) -> bool {
    #[cfg(feature = "app-test")]
    if !test_mutation(key, true) {
        return false;
    }
    with_rows(|s| s.add(key, password)).is_ok() && save()
}
pub(crate) fn remove(key: &[u8]) -> bool {
    #[cfg(feature = "app-test")]
    if !test_mutation(key, false) {
        return false;
    }
    with_rows(|s| {
        let Some(i) = s.find(key) else { return false };
        s.rows.remove(i);
        if s.last == key {
            s.last.clear()
        }
        log(Event::Removed, 0, 0);
        true
    }) && save()
}
pub struct Store;
impl Credentials for Store {
    fn load() {
        xp_wifi_store_load();
    }
    fn count() -> u32 {
        xp_wifi_store_count() as u32
    }
    fn has(ssid: &[u8]) -> bool {
        with_rows(|s| s.find(ssid).is_some())
    }
    fn lookup(key: Option<&[u8]>) -> Result<Option<Credential>, Error> {
        with_rows(|s| {
            if key.is_none() && s.last.is_empty() {
                return Ok(None);
            }
            let Some(i) = s.find(key.unwrap_or(&s.last)) else {
                return Ok(None);
            };
            let r = &s.rows[i];
            Ok(Some(Credential {
                ssid: copy(&r.ssid)?,
                password: copy(&r.password)?,
            }))
        })
    }
    fn save(ssid: &[u8], password: &[u8]) {
        add(ssid, password);
    }
    fn remove(ssid: &[u8]) {
        remove(ssid);
    }
    fn last(ssid: &[u8]) {
        if with_rows(|s| {
            if s.last == ssid {
                return false;
            }
            let Ok(last) = copy(ssid) else { return false };
            s.last = last;
            true
        }) {
            save();
        }
    }
}

// mbedTLS decides which malformed encodings are accepted, including whitespace.
unsafe fn password(
    json: &JsonOps,
    root: JsonPath,
    i: usize,
    resave: &mut bool,
) -> Result<Option<Vec<u8>>, Error> {
    let input = json.text(&root.field(i, c"password_obf"));
    let mut n = 0;
    if input.len != 0 {
        let decode = XP_WIFI_STORAGE.decode;
        let status = decode(ptr::null_mut(), 0, &mut n, input.data, input.len);
        if status != 0 && status != -0x002a {
            log(Event::Query, status as usize, 0)
        } else {
            if n > MAX_PASSWORD {
                return Ok(None);
            }
            let mut out = Vec::new();
            out.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
            let status = decode(out.as_mut_ptr(), n, &mut n, input.data, input.len);
            if status == 0 {
                out.set_len(n);
                xp_store_xor(out.as_mut_ptr(), n, (XP_WIFI_STORAGE.key)(), 6);
                return Ok(Some(out));
            }
            log(Event::Decode, status as usize, 0);
        }
    }
    let legacy = slice(json.text(&root.field(i, c"password")));
    if legacy.len() > MAX_PASSWORD {
        return Ok(None);
    }
    *resave |= !legacy.is_empty();
    copy(legacy).map(Some)
}

unsafe fn parse(json: &JsonOps) -> Result<(State, bool), Error> {
    let root = JsonPath::root(c"credentials");
    let mut state = State {
        #[cfg(feature = "app-test")]
        observer: None,
        last: copy(slice(json.root_text(c"lastConnectedSsid")))?,
        rows: Vec::new(),
    };
    let size = json.num(&root, JsonQuery::ArraySize, 0) as usize;
    state
        .rows
        .try_reserve_exact(size.min(LIMIT))
        .map_err(|_| Error::Capacity)?;
    let mut resave = false;
    for index in 0..size {
        if state.rows.len() == LIMIT {
            break;
        }
        let ssid = copy(slice(json.text(&root.field(index, c"ssid"))))?;
        let length = root.field(index, c"password_len");
        let has_length = json.num(&length, JsonQuery::Null, 0) == 0;
        let expected = json.num(&length, JsonQuery::Usize, 0) as usize;
        if has_length {
            if json.num(&length, JsonQuery::IsUsize, 0) == 0 {
                diagnostic(RowEvent::InvalidLength, 0, 0);
                resave = true;
                continue;
            }
            if expected > MAX_PASSWORD {
                diagnostic(RowEvent::OversizeLength, expected, 0);
                resave = true;
                continue;
            }
        }
        let Some(pass) = password(json, root, index, &mut resave)? else {
            diagnostic(RowEvent::OversizePassword, 0, 0);
            resave = true;
            continue;
        };

        let mut valid = true;
        if has_length {
            if pass.len() != expected {
                diagnostic(RowEvent::LengthMismatch, expected, pass.len());
                valid = false;
            }
        } else {
            resave = true;
        }
        let checksum = root.field(index, c"password_crc32");
        if json.num(&checksum, JsonQuery::IsU32, 0) != 0 {
            if xp_core::crc32(&pass) != json.num(&checksum, JsonQuery::U32, 0) as u32 {
                diagnostic(RowEvent::ChecksumMismatch, 0, 0);
                valid = false;
            }
        } else if json.num(&checksum, JsonQuery::Null, 0) != 0 {
            resave = true;
        } else {
            diagnostic(RowEvent::InvalidChecksum, 0, 0);
            valid = false;
        }
        if !valid {
            resave = true;
            continue;
        }
        state.rows.push(Credential {
            ssid,
            password: pass,
        });
    }
    diagnostic(RowEvent::Loaded, state.rows.len(), 0);
    if resave {
        diagnostic(RowEvent::Resave, 0, 0)
    }
    Ok((state, resave))
}

pub(super) unsafe fn encode(pass: &[u8], out: &mut Vec<u8>) -> bool {
    out.clear();
    if pass.is_empty() {
        return true;
    }
    let Some(n) = pass
        .len()
        .div_ceil(3)
        .checked_mul(4)
        .and_then(|n| n.checked_add(1))
    else {
        return false;
    };
    if out.try_reserve_exact(n).is_err() {
        return false;
    }
    let mut block = [0u8; 48];
    for part in pass.chunks(block.len()) {
        block[..part.len()].copy_from_slice(part);
        xp_store_xor(block.as_mut_ptr(), part.len(), (XP_WIFI_STORAGE.key)(), 6);
        let mut written = 0;
        if (XP_WIFI_STORAGE.encode)(
            out.as_mut_ptr().add(out.len()),
            n - out.len(),
            &mut written,
            block.as_ptr(),
            part.len(),
        ) != 0
        {
            return false;
        }
        out.set_len(out.len() + written);
    }
    true
}
unsafe fn emit(json: &JsonOps) -> bool {
    let put = |path: &JsonPath, text: &[u8]| {
        (json.put)(json.ctx, path, JsonWrite::String as u32, 0, bytes(text))
    };
    let root = JsonPath::root(c"credentials");
    with_rows(|s| {
        put(&JsonPath::root(c"lastConnectedSsid"), &s.last);
        json.put(&root, JsonWrite::Array, 0);
        let mut out = Vec::new();
        for (i, r) in s.rows.iter().enumerate() {
            put(&root.field(i, c"ssid"), &r.ssid);
            if !encode(&r.password, &mut out) {
                return false;
            }
            put(&root.field(i, c"password_obf"), &out);
            json.put(
                &root.field(i, c"password_len"),
                JsonWrite::Number,
                r.password.len() as u64,
            );
            json.put(
                &root.field(i, c"password_crc32"),
                JsonWrite::Number,
                xp_core::crc32(&r.password) as u64,
            );
        }
        true
    })
}
fn file<T>(f: impl FnOnce(&Storage, *mut c_void) -> T) -> T {
    let _guard = Guard::acquire(Lock::File);
    let mut storage = MaybeUninit::<[usize; 8]>::uninit();
    let p = storage.as_mut_ptr().cast();
    unsafe {
        let io = &XP_WIFI_STORAGE;
        (io.init)(p);
        let result = f(io, p);
        (io.destroy)(p);
        result
    }
}
fn save() -> bool {
    #[cfg(feature = "app-test")]
    if with_rows(|s| s.observer.is_some()) {
        return true;
    }
    file(|io, p| unsafe {
        let mut storage = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        wire::xp_store_output(storage.as_mut_ptr(), p, io.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        let ok = emit(json);
        (io.mkdir)();
        if ok && wire::xp_store_output_finish(json) && (io.write)(p) {
            return true;
        }
        log(Event::Write, 0, 0);
        false
    })
}
#[no_mangle]
pub extern "C" fn xp_wifi_store_load() -> bool {
    let result = file(|io, p| unsafe {
        if !(io.exists)() {
            return None;
        }
        let raw = (io.read)(p);
        if raw.len == 0 {
            log(Event::Empty, 0, 0);
            return None;
        }
        let mut storage = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        let error = wire::xp_store_input(
            storage.as_mut_ptr(),
            c"/.crosspoint/wifi.json".as_ptr(),
            raw,
            ops.as_mut_ptr(),
        );
        if error != 0 {
            log(Event::Parse, error as usize, 0);
            return None;
        }
        let result = with_rows(|s| {
            let (next, resave) = parse(ops.assume_init_ref()).ok()?;
            *s = next;
            Some(resave)
        });
        wire::xp_store_input_close(storage.as_mut_ptr());
        result
    });
    if result == Some(true) && !save() {
        log(Event::Resave, 0, 0)
    }
    result.is_some()
}

type Visitor = unsafe extern "C" fn(*mut c_void, Bytes, Bytes);
#[no_mangle]
pub extern "C" fn xp_wifi_store_count() -> usize {
    with_rows(|s| s.rows.len())
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_find(key: Bytes, ctx: *mut c_void, visit: Visitor) -> bool {
    with_rows(|s| {
        let Some(i) = s.find(slice(key)) else {
            return false;
        };
        let r = &s.rows[i];
        visit(ctx, bytes(&r.ssid), bytes(&r.password));
        true
    })
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_at(i: usize, ctx: *mut c_void, visit: Visitor) -> bool {
    with_rows(|s| {
        let Some(r) = s.rows.get(i) else { return false };
        visit(ctx, bytes(&r.ssid), bytes(&r.password));
        true
    })
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_last(ctx: *mut c_void, visit: Visitor) {
    with_rows(|s| visit(ctx, bytes(&s.last), bytes(&[])))
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_add(key: Bytes, pass: Bytes) -> bool {
    add(slice(key), slice(pass))
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_remove(key: Bytes) -> bool {
    remove(slice(key))
}

// Exercise the same snapshots as the other stores in the host differential oracle.
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_read(json: &JsonOps) -> bool {
    let Ok((next, _)) = parse(json) else {
        return false;
    };
    with_rows(|s| *s = next);
    true
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_emit(json: &JsonOps) {
    assert!(emit(json));
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_wifi_save() -> bool {
    save()
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_last(ssid: Bytes) {
    Store::last(slice(ssid))
}

// The web transcript harness injects failures before mutation and owns no SD.
#[cfg(feature = "app-test")]
type Observer = unsafe extern "C" fn(Bytes, bool) -> bool;
#[cfg(feature = "app-test")]
fn test_mutation(key: &[u8], add: bool) -> bool {
    with_rows(|s| s.observer).is_none_or(|f| unsafe { f(bytes(key), add) })
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_reset(observer: Option<Observer>) {
    with_rows(|s| {
        s.observer = observer;
        s.rows = Vec::new();
        s.last = Vec::new();
    });
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_seed(key: Bytes, password: Bytes) {
    with_rows(|s| {
        s.rows.push(Credential {
            ssid: slice(key).to_vec(),
            password: slice(password).to_vec(),
        })
    });
}
