//! Credential stores of the OPDS browser. The token and passphrase vectors
//! stay native: boot loads them, and the browser borrows them here for one
//! operation. The LCP device identity is owned here. No leaf in this file
//! enters PersistableStore, ObfuscationUtils or another Rust export.
use super::{device::Scratch, *};
extern crate alloc;
use alloc::vec::Vec;
use core::{cell::UnsafeCell, ffi::CStr};

type Ptr = *mut c_void;
unsafe extern "C" {
    safe fn xp_store_tokens_lock(take: bool);
    safe fn xp_store_tokens_count() -> usize;
    fn xp_store_tokens_field(i: usize, f: u32) -> Bytes;
    fn xp_store_tokens_set(p: Ptr, i: usize, f: u32, value: Bytes);
    fn xp_store_tokens_init(p: Ptr);
    fn xp_store_tokens_destroy(p: Ptr);
    safe fn xp_store_tokens_clear();
    safe fn xp_store_tokens_reserve(n: usize);
    fn xp_store_tokens_append(p: Ptr);
    fn xp_store_tokens_erase(i: usize);
    safe fn xp_passphrases_lock(take: bool);
    safe fn xp_passphrases_count() -> usize;
    fn xp_passphrases_field(i: usize, f: u32) -> Bytes;
    fn xp_passphrases_put(i: usize, provider: Bytes, key: Bytes);
    fn xp_passphrases_erase(i: usize);
}
const TOKENS: &CStr = c"/.crosspoint/opds_tokens.json";
const PASSPHRASES: &CStr = c"/.crosspoint/lcp_passphrases.json";
const DEVICE: &CStr = c"/.crosspoint/lcp_device.json";

/// Diagnostics the native stores printed.
#[repr(u32)]
enum Log {
    WriteFailed = 0,
    DecodeQuery = 1,
    DecodeFailed = 2,
}

// One String for a document, constructed in this block for one operation.
type Block = [usize; 8];
struct Text;
impl Text {
    fn with<T>(f: impl FnOnce(Ptr) -> T) -> T {
        let mut block = MaybeUninit::<Block>::uninit();
        let p = block.as_mut_ptr().cast();
        unsafe {
            xp_store_init(p);
            let result = f(p);
            xp_store_destroy(p);
            result
        }
    }
}
use core::mem::MaybeUninit;

// PersistableStore::saveToFile: hold the store mutex, serialize, create
// /.crosspoint, then write only a completed document.
unsafe fn save(
    path: &'static CStr,
    lock: unsafe extern "C" fn(bool),
    emit: impl FnOnce(&JsonOps) -> bool,
) -> bool {
    lock(true);
    let ok = Text::with(|p| {
        let mut storage = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        wire::xp_store_output(storage.as_mut_ptr(), p, xp_store_append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        let emitted = emit(json);
        xp_store_mkdir();
        emitted && wire::xp_store_output_finish(json) && xp_store_write(path.as_ptr(), p)
    });
    if !ok {
        xp_store_log(Log::WriteFailed as u32, path.as_ptr(), 0);
    }
    lock(false);
    ok
}

// obfuscation::obfuscateToBase64 written as StoreJson's putEncoded.
unsafe fn put_encoded(json: &JsonOps, path: &JsonPath, plain: &[u8], scratch: &mut Vec<u8>) {
    let value = if plain.is_empty() {
        Bytes {
            data: b"".as_ptr(),
            len: 0,
        }
    } else if wifi::encode(plain, scratch) && !scratch.is_empty() {
        Bytes {
            data: scratch.as_ptr(),
            len: scratch.len(),
        }
    } else {
        Bytes {
            data: ptr::null(),
            len: usize::MAX,
        }
    };
    (json.put)(json.ctx, path, JsonWrite::String as u32, 0, value)
}

// obfuscation::deobfuscateFromBase64(text, limit): strlen input, the
// device key and the existing mbedTLS decoder.
unsafe fn decode(encoded: &[u8], limit: usize) -> Option<Vec<u8>> {
    unsafe extern "C" fn resize(p: *mut c_void, n: usize) -> *mut u8 {
        let v = &mut *p.cast::<Vec<u8>>();
        if n > v.len() && v.try_reserve_exact(n - v.len()).is_err() {
            return ptr::null_mut();
        }
        v.resize(n, 0);
        v.as_mut_ptr()
    }
    let input = encoded.split(|&c| c == 0).next().unwrap_or_default();
    let mut out = Vec::new();
    let ops = DecodeOps {
        ctx: ptr::from_mut(&mut out).cast(),
        resize,
    };
    let mut error = 0;
    let status = if input.is_empty() {
        1
    } else {
        xp_store_decode(input.as_ptr(), input.len(), limit, &ops, &mut error)
    };
    if status == 2 {
        xp_store_log(Log::DecodeQuery as u32, ptr::null(), error);
    }
    if status == 4 {
        xp_store_log(Log::DecodeFailed as u32, ptr::null(), error);
    }
    if status != 0 {
        out.clear();
    }
    (status != 5).then_some(out)
}

// ---- OPDS tokens -------------------------------------------------------

struct TokenRows(Ptr);
impl super::Vector for TokenRows {
    const KIND: StoreKind = StoreKind::Tokens;
    const PATH: &'static CStr = TOKENS;
    fn count(&self) -> usize {
        xp_store_tokens_count()
    }
    fn field(&self, i: usize, f: usize) -> &[u8] {
        unsafe { super::slice(xp_store_tokens_field(i, f as u32)) }
    }
    fn set(&mut self, i: usize, f: usize, s: &[u8]) {
        unsafe { xp_store_tokens_set(self.0, i, f as u32, super::span(s)) }
    }
    fn clear(&mut self) {
        xp_store_tokens_clear()
    }
    fn reserve(&mut self, n: usize) {
        xp_store_tokens_reserve(n)
    }
    fn reset(&mut self) {
        unsafe {
            xp_store_tokens_destroy(self.0);
            xp_store_tokens_init(self.0)
        }
    }
    fn append(&mut self) {
        unsafe { xp_store_tokens_append(self.0) }
    }
    fn erase(&mut self, i: usize) {
        unsafe { xp_store_tokens_erase(i) }
    }
    fn diagnostic(&mut self, _: u32, _: usize) {}
}

struct TokenFile(Ptr);
impl super::File for TokenFile {
    fn lock(&mut self, take: bool) {
        unsafe {
            xp_store_tokens_lock(take);
            if take {
                xp_store_init(self.0)
            }
        }
    }
    fn exists(&self) -> bool {
        unsafe { xp_store_exists(TOKENS.as_ptr()) }
    }
    fn read(&mut self) -> &[u8] {
        unsafe { super::slice(xp_store_read(TOKENS.as_ptr(), self.0)) }
    }
    fn begin_output(&mut self) {}
    fn append(&mut self, b: &[u8]) -> bool {
        unsafe { xp_store_append(self.0, b.as_ptr(), b.len()) }
    }
    fn mkdir(&mut self) {
        xp_store_mkdir()
    }
    fn write(&mut self) -> bool {
        unsafe { xp_store_write(TOKENS.as_ptr(), self.0) }
    }
    fn close(&mut self) {
        unsafe { xp_store_destroy(self.0) }
    }
    fn failed_resave(&mut self) {}
}

fn with_tokens<T>(f: impl FnOnce(&mut super::Store<TokenRows, Scratch, TokenFile>) -> T) -> T {
    let mut row = MaybeUninit::<[usize; 32]>::uninit();
    let mut bytes = MaybeUninit::<Block>::uninit();
    let p = row.as_mut_ptr().cast();
    unsafe {
        xp_store_tokens_init(p);
        let result = f(&mut super::Store {
            vector: TokenRows(p),
            codec: Scratch::default(),
            file: TokenFile(bytes.as_mut_ptr().cast()),
        });
        xp_store_tokens_destroy(p);
        result
    }
}

/// OPDS_TOKENS.get(key): access, refresh and refresh URL, empty when absent.
pub(crate) fn tokens(key: &[u8]) -> Option<[Vec<u8>; 3]> {
    with_tokens(|store| {
        let Some(row) = store.find(key) else {
            return Some(Default::default());
        };
        let mut out: [Vec<u8>; 3] = Default::default();
        for (f, slot) in out.iter_mut().enumerate() {
            let value = super::Vector::field(&store.vector, row, f + 1);
            slot.try_reserve_exact(value.len()).ok()?;
            slot.extend_from_slice(value);
        }
        Some(out)
    })
}

/// OPDS_TOKENS.put(key, tokens).
pub(crate) fn put_tokens(key: &[u8], access: &[u8], refresh: &[u8], endpoint: &[u8]) -> bool {
    let ok = with_tokens(|store| store.token_put([key, access, refresh, endpoint]));
    if !ok {
        unsafe { xp_store_log(Log::WriteFailed as u32, TOKENS.as_ptr(), 0) };
    }
    ok
}

// ---- LCP passphrases ---------------------------------------------------

const MAX_PROVIDERS: usize = 8;

fn passphrase_at(i: usize, f: u32) -> &'static [u8] {
    unsafe { super::slice(xp_passphrases_field(i, f)) }
}

/// LCP_PASSPHRASES.get(provider).
pub(crate) fn passphrase(provider: &[u8]) -> Option<Vec<u8>> {
    let count = xp_passphrases_count();
    let mut out = Vec::new();
    if let Some(i) = (0..count).find(|&i| passphrase_at(i, 0) == provider) {
        let value = passphrase_at(i, 1);
        out.try_reserve_exact(value.len()).ok()?;
        out.extend_from_slice(value);
    }
    Some(out)
}

/// LCP_PASSPHRASES.put(provider, hash) for a non-empty hash.
pub(crate) fn put_passphrase(provider: &[u8], hash: &[u8]) -> bool {
    let count = xp_passphrases_count();
    let span = super::span;
    unsafe {
        if let Some(i) = (0..count).find(|&i| passphrase_at(i, 0) == provider) {
            if passphrase_at(i, 1) == hash {
                return true;
            }
            xp_passphrases_put(i, span(provider), span(hash));
        } else {
            if count >= MAX_PROVIDERS {
                xp_passphrases_erase(0);
            }
            xp_passphrases_put(usize::MAX, span(provider), span(hash));
        }
        save(PASSPHRASES, xp_passphrases_lock, |json| {
            let root = JsonPath::root(c"passphrases");
            json.put(&root, JsonWrite::Array, 0);
            let mut scratch = Vec::new();
            for i in 0..xp_passphrases_count() {
                let path = root.field(i, c"provider");
                (json.put)(
                    json.ctx,
                    &path,
                    JsonWrite::String as u32,
                    0,
                    span(passphrase_at(i, 0)),
                );
                put_encoded(
                    json,
                    &root.field(i, c"key_obf"),
                    passphrase_at(i, 1),
                    &mut scratch,
                );
            }
            true
        })
    }
}

// ---- LCP device identity -----------------------------------------------

/// lcpdevice::LcpDeviceStore and the lazy-load flag of LcpDevice.cpp.
pub(crate) struct Device {
    pub loaded: bool,
    pub(crate) decode_failed: bool,
    pub id: Vec<u8>,
    pub private: Vec<u8>,
}
struct Shared(UnsafeCell<Device>);
// Only the loop task runs the browser, and the closure cannot keep a borrow.
unsafe impl Sync for Shared {}
static IDENTITY: Shared = Shared(UnsafeCell::new(Device {
    loaded: false,
    decode_failed: false,
    id: Vec::new(),
    private: Vec::new(),
}));
pub(crate) fn device<T>(f: impl FnOnce(&mut Device) -> T) -> T {
    f(unsafe { &mut *IDENTITY.0.get() })
}

impl Device {
    /// Missing, damaged and short records still use the old enrollment
    /// policy. Only a refused decode must stop enrollment and allow retry.
    pub fn ensure_loaded(&mut self) -> bool {
        if !self.loaded {
            self.load();
            self.loaded = !self.decode_failed;
        }
        self.loaded
    }
    fn install(&mut self, private: Option<Vec<u8>>) -> bool {
        self.decode_failed = private.is_none();
        self.private = private.unwrap_or_default();
        if self.decode_failed {
            self.id.clear();
        }
        !self.decode_failed
    }

    /// LcpDeviceStore::loadFromFile. Fields stay as they were when the file
    /// is missing, empty or not JSON.
    pub fn load(&mut self) -> bool {
        Text::with(|p| unsafe {
            let mut storage = MaybeUninit::uninit();
            let mut ops = MaybeUninit::uninit();
            if !xp_store_read_document(DEVICE.as_ptr(), p, storage.as_mut_ptr(), ops.as_mut_ptr()) {
                return false;
            }
            let json = ops.assume_init_ref();
            let text = |key: &'static CStr| {
                let b = json.text(&JsonPath::root(key));
                let s = super::slice(b);
                s.split(|&c| c == 0).next().unwrap_or_default()
            };
            let id = text(c"device_id");
            let ok = self.id.try_reserve_exact(id.len()).is_ok();
            if ok {
                self.id.clear();
                self.id.extend_from_slice(id);
            }
            let private = decode(text(c"priv_obf"), 64);
            wire::xp_store_input_close(storage.as_mut_ptr());
            self.install(private) && ok
        })
    }
    /// LcpDeviceStore::saveToFile.
    pub fn save(&self) -> bool {
        if self.decode_failed {
            return false;
        }
        unsafe extern "C" fn no_lock(_: bool) {}
        unsafe {
            save(DEVICE, no_lock, |json| {
                (json.put)(
                    json.ctx,
                    &JsonPath::root(c"device_id"),
                    JsonWrite::String as u32,
                    0,
                    super::span(&self.id),
                );
                let mut scratch = Vec::new();
                put_encoded(
                    json,
                    &JsonPath::root(c"priv_obf"),
                    &self.private,
                    &mut scratch,
                );
                true
            })
        }
    }
}

// The settings_store credential oracle drives the two stores the browser
// writes, with the real SD, codec and native vector leaves, and compares
// every file with OPDS_TOKENS.put, LCP_PASSPHRASES.put and LcpDeviceStore.
#[cfg(feature = "app-test")]
mod host {
    use super::*;
    type Visit = unsafe extern "C" fn(*mut c_void, u32, Bytes);
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_opds_tokens_put(values: *const Bytes) -> bool {
        let f = |i| super::super::slice(*values.add(i));
        put_tokens(f(0), f(1), f(2), f(3))
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_opds_tokens_get(
        key: Bytes,
        ctx: *mut c_void,
        visit: Visit,
    ) -> bool {
        let Some(values) = tokens(super::super::slice(key)) else {
            return false;
        };
        for (i, value) in values.iter().enumerate() {
            visit(ctx, i as u32, super::super::span(value));
        }
        true
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_passphrase_put(provider: Bytes, hash: Bytes) -> bool {
        put_passphrase(super::super::slice(provider), super::super::slice(hash))
    }
    /// LcpDeviceStore::saveToFile with these fields.
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_device_save(id: Bytes, private: Bytes) -> bool {
        device(|d| {
            d.id.clear();
            d.id.extend_from_slice(super::super::slice(id));
            d.private.clear();
            d.private.extend_from_slice(super::super::slice(private));
            d.save()
        })
    }
    /// LcpDeviceStore::loadFromFile over these prior fields; reports the
    /// result and both fields after it.
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_device_load(
        id: Bytes,
        private: Bytes,
        ctx: *mut c_void,
        visit: Visit,
    ) -> bool {
        device(|d| {
            d.id.clear();
            d.id.extend_from_slice(super::super::slice(id));
            d.private.clear();
            d.private.extend_from_slice(super::super::slice(private));
            let ok = d.load();
            visit(ctx, 0, super::super::span(&d.id));
            visit(ctx, 1, super::super::span(&d.private));
            ok
        })
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_passphrase_get(
        provider: Bytes,
        ctx: *mut c_void,
        visit: Visit,
    ) -> bool {
        let Some(value) = passphrase(super::super::slice(provider)) else {
            return false;
        };
        visit(ctx, 0, super::super::span(&value));
        true
    }
}
