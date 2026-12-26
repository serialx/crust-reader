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

const PATH: &core::ffi::CStr = c"/.crosspoint/wifi.json";
const LIMIT: usize = 8;
const MAX_PASSWORD: usize = 64;
unsafe extern "C" {
    safe fn xp_wifi_lock(file: bool, acquire: bool);
    fn xp_wifi_message(debug: bool, message: *const core::ffi::c_char);
    safe fn xp_wifi_loaded(n: usize);
    safe fn xp_wifi_full(limit: usize);
    safe fn xp_wifi_oversize(n: usize);
    safe fn xp_wifi_mismatch(expected: usize, actual: usize);
    safe fn xp_wifi_resave_failed();
}
#[derive(Clone, Copy)]
enum Lock {
    Rows,
    File,
}
struct Guard(Lock);
impl Guard {
    fn acquire(lock: Lock) -> Self {
        xp_wifi_lock(matches!(lock, Lock::File), true);
        Self(lock)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        xp_wifi_lock(matches!(self.0, Lock::File), false)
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
use document::{bytes, slice};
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
            message(true, c"Updated credentials");
        } else {
            if self.rows.len() >= LIMIT {
                if DEBUG {
                    xp_wifi_full(LIMIT);
                }
                return Err(Error::Capacity);
            }
            self.rows
                .try_reserve_exact(1)
                .map_err(|_| Error::Capacity)?;
            self.rows.push(Credential {
                ssid: copy(key)?,
                password: copy(pass)?,
            });
            message(true, c"Added credentials");
        }
        Ok(())
    }
}
const ERRORS: bool = !cfg!(xp_log_level = "off");
const DEBUG: bool = !cfg!(any(
    xp_log_level = "off",
    xp_log_level = "0",
    xp_log_level = "1"
));

fn message(debug: bool, text: &'static core::ffi::CStr) {
    if ERRORS && (!debug || DEBUG) {
        // SAFETY: Only static, terminated messages reach the native log.
        unsafe { xp_wifi_message(debug, text.as_ptr()) }
    }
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
        message(true, c"Removed credentials");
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
        let decode = xp_store_decode_base64;
        let status = decode(ptr::null_mut(), 0, &mut n, input.data, input.len);
        if status != 0 && status != -0x002a {
            xp_store_log(1, ptr::null(), status)
        } else {
            if n > MAX_PASSWORD {
                return Ok(None);
            }
            let mut out = Vec::new();
            out.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
            let status = decode(out.as_mut_ptr(), n, &mut n, input.data, input.len);
            if status == 0 {
                out.set_len(n);
                transform(&mut out, &*xp_store_key().cast());
                return Ok(Some(out));
            }
            xp_store_log(2, ptr::null(), status);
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
                message(false, c"Discarding corrupted password (invalid length)");
                resave = true;
                continue;
            }
            if expected > MAX_PASSWORD {
                if ERRORS {
                    xp_wifi_oversize(expected);
                }
                resave = true;
                continue;
            }
        }
        let Some(pass) = password(json, root, index, &mut resave)? else {
            message(false, c"Discarding oversized password");
            resave = true;
            continue;
        };

        let mut valid = true;
        if has_length {
            if pass.len() != expected {
                if ERRORS {
                    xp_wifi_mismatch(expected, pass.len());
                }
                valid = false;
            }
        } else {
            resave = true;
        }
        let checksum = root.field(index, c"password_crc32");
        if json.num(&checksum, JsonQuery::IsU32, 0) != 0 {
            if xp_core::crc32(&pass) != json.num(&checksum, JsonQuery::U32, 0) as u32 {
                message(false, c"Discarding corrupted password (checksum mismatch)");
                valid = false;
            }
        } else if json.num(&checksum, JsonQuery::Null, 0) != 0 {
            resave = true;
        } else {
            message(false, c"Discarding corrupted password (invalid checksum)");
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
    if DEBUG {
        xp_wifi_loaded(state.rows.len());
    }
    if resave {
        message(true, c"Resaving JSON with obfuscated passwords")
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
        transform(&mut block[..part.len()], &*xp_store_key().cast());
        let mut written = 0;
        if xp_store_encode_base64(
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
fn file<T>(f: impl FnOnce(*mut c_void) -> T) -> T {
    let _guard = Guard::acquire(Lock::File);
    document::with(f)
}
fn save() -> bool {
    #[cfg(feature = "app-test")]
    if with_rows(|s| s.observer.is_some()) {
        return true;
    }
    file(|p| unsafe {
        let mut storage = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        wire::xp_store_output(storage.as_mut_ptr(), p, xp_store_append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        let ok = emit(json);
        xp_store_mkdir();
        if ok && wire::xp_store_output_finish(json) && xp_store_write(PATH.as_ptr(), p) {
            return true;
        }
        xp_store_log(0, PATH.as_ptr(), 0);
        false
    })
}
fn xp_wifi_store_count() -> usize {
    with_rows(|s| s.rows.len())
}

fn xp_wifi_store_load() -> bool {
    // SAFETY: The file guard pins the document until the input is closed.
    let result = file(|p| unsafe {
        let mut storage = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        if !read_document(PATH.as_ptr(), p, storage.as_mut_ptr(), ops.as_mut_ptr()) {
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
    if result == Some(true) && !save() && ERRORS {
        xp_wifi_resave_failed()
    }
    result.is_some()
}

#[cfg(feature = "app-test")]
include!("../../../../../test/settings_store/wifi.rs");
