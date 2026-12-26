//! The browser shares the three boot owners. The LCP device identity is
//! independent and is loaded lazily.
use super::*;
extern crate alloc;
use alloc::vec::Vec;
use core::{cell::UnsafeCell, ffi::CStr};

type Ptr = *mut c_void;
const TOKENS: &CStr = c"/.crosspoint/opds_tokens.json";
const PASSPHRASES: &CStr = c"/.crosspoint/lcp_passphrases.json";
const DEVICE: &CStr = c"/.crosspoint/lcp_device.json";

/// Diagnostics the native stores printed.
#[repr(u32)]
enum Log {
    WriteFailed = 0,
}

// One String for a document, constructed in this block for one operation.
type Block = [usize; 8];
pub(super) struct Text;
impl Text {
    pub(super) fn with<T>(f: impl FnOnce(Ptr) -> T) -> T {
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
    lock: impl Fn(bool),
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

// The identity owner distinguishes an allocation refusal from invalid input.
unsafe fn decode(encoded: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match codec::decode(encoded, limit, codec::Destination::Identity(&mut out)) {
        Ok(()) => {}
        Err(codec::Error::Memory) => return None,
        Err(_) => out.clear(),
    }
    Some(out)
}

impl StoreKind {
    pub(in crate::settings) fn grow(self, capacity: usize) {
        let block = self.block();
        let old = block.capacity.load(Relaxed);
        if old < capacity {
            let w = self.width();
            // SAFETY: only the owner relocates the live prefix, between row loans.
            let p =
                unsafe { xp_strings_grow(self.data(), self.count() * w, old * w, capacity * w) };
            block.data.store(p, Relaxed);
            block.capacity.store(capacity, Relaxed);
        }
    }
    pub(in crate::settings) fn reserve(self, n: usize) {
        self.grow(n);
    }
    pub(in crate::settings) fn clear(self) {
        // SAFETY: destroy just the contiguous initialized prefix, keeping capacity.
        unsafe { xp_strings_clear(self.data(), self.count(), self.width()) };
        self.len().store(0, Relaxed);
    }
    pub(in crate::settings) fn append(self, row: TextPtr) {
        let n = self.count();
        if n == self.block().capacity.load(Relaxed) {
            self.grow((2 * n).max(1));
        }
        // SAFETY: the scratch row is initialized. Growth just ensured one free row.
        unsafe { xp_strings_move(self.data(), n * self.width(), row, self.width()) };
        self.len().store(n + 1, Relaxed);
    }
    pub(in crate::settings) fn erase(self, index: usize) {
        let n = self.count();
        let w = self.width();
        // SAFETY: only erase an index found in the initialized prefix.
        debug_assert!(index < n);
        unsafe { xp_strings_erase(self.data(), index * w, n * w, w) };
        self.len().store(n - 1, Relaxed);
    }
    pub(in crate::settings) fn field(self, i: usize, f: usize) -> Bytes {
        // SAFETY: the caller checks the row before a read. The schema bounds f.
        unsafe { xp_strings_read(self.data(), i * self.width() + f) }
    }
}

// Boot and legacy rewrite use the native String codec. Visits decode into
// fallible Vec scratch and may block writes until the next successful load.
struct Boot<'a> {
    row: Pending<'a>,
    encoded: TextPtr,
}
impl Rows for Boot<'_> {
    fn count(&self) -> usize {
        self.row.count()
    }
    fn get(&self, i: usize, f: u32) -> &[u8] {
        self.row.field(i, f as usize)
    }
    fn set(&mut self, i: usize, f: u32, b: &[u8]) {
        self.row.set(i, f as usize, b);
    }
    fn clear(&mut self) {
        self.row.clear()
    }
    fn reserve(&mut self, n: usize) {
        self.row.reserve(n)
    }
    fn reset(&mut self) {
        self.row.reset()
    }
    fn append(&mut self) {
        self.row.append()
    }
    fn erase(&mut self, i: usize) {
        self.row.erase(i)
    }
    fn loaded(&mut self, resave: bool) {
        xp_credential_loaded(self.row.kind as u32, self.count(), resave);
    }
    fn decode(&mut self, f: u32, b: &[u8], limit: usize) -> bool {
        let input = b.split(|&x| x == 0).next().unwrap_or_default();
        // SAFETY: each schema field is decoded once into a fresh scratch string.
        unsafe {
            let p = xp_strings_at(self.row.ptr(), f as usize);
            codec::decode(input, limit, codec::Destination::Native(p)).is_ok()
        }
    }
    fn encoded(&mut self, i: usize, f: u32) -> Bytes {
        let plain = span(self.get(i, f));
        // SAFETY: keep the previous String until the next encoding finishes.
        let encoded = Text::with(|tmp| unsafe {
            xp_credential_encoded(self.encoded, tmp, xp_store_encode(tmp, plain))
        });
        if !self.get(i, f).is_empty() && encoded.len == 0 {
            Bytes {
                data: ptr::null(),
                len: usize::MAX,
            }
        } else {
            encoded
        }
    }
}
struct Guard(StoreKind);
impl Drop for Guard {
    fn drop(&mut self) {
        xp_credential_lock(self.0 as u32, false)
    }
}
impl StoreKind {
    fn lock(self) -> Guard {
        xp_credential_lock(self as u32, true);
        Guard(self)
    }
    pub(in crate::settings) fn parse(self, json: &JsonOps) -> bool {
        let row = UnsafeCell::new(MaybeUninit::uninit());
        let mut boot = Boot {
            row: Pending::new(self, &row),
            encoded: ptr::null_mut(),
        };
        // SAFETY: the parser owns all borrowed spans until parse returns.
        unsafe { xp_store_rows_load(self, json, &mut boot) }
    }
    pub(in crate::settings) fn emit(self, json: &JsonOps) {
        Text::with(|encoded| {
            let mut boot = Boot {
                row: Pending {
                    kind: self,
                    slot: None,
                },
                encoded,
            };
            // SAFETY: emission borrows the loaded rows and a stationary output.
            unsafe { xp_store_rows_save(self, json, &mut boot) }
        })
    }
    pub(crate) fn load(self) -> bool {
        let guard = self.lock();
        // SAFETY: Text lends a live String through parser shutdown.
        let resave = browser::Text::with(|p| unsafe { read_credentials(self, p) });
        if resave.is_some() && matches!(self, Self::Opds) {
            BLOCKED.store(false, Relaxed);
        }
        drop(guard);
        if resave == Some(true) && !self.save() {
            xp_servers_resave_failed()
        }
        resave.is_some()
    }
    fn save(self) -> bool {
        let _guard = self.lock();
        if matches!(self, Self::Opds) && BLOCKED.load(Relaxed) {
            return false;
        }
        // SAFETY: Text lends a stable String until the card returns.
        browser::Text::with(|p| unsafe { write_credentials(self, p) })
    }
}

// ---- OPDS tokens -------------------------------------------------------

fn with_tokens<T>(f: impl FnOnce(&mut device::Device<'_>) -> T) -> T {
    device::visit(StoreKind::Tokens, f)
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
    unsafe { super::slice(StoreKind::Passphrases.field(i, f as usize)) }
}

/// LCP_PASSPHRASES.get(provider).
pub(crate) fn passphrase(provider: &[u8]) -> Option<Vec<u8>> {
    let count = StoreKind::Passphrases.count();
    let mut out = Vec::new();
    if let Some(i) = (0..count).find(|&i| passphrase_at(i, 0) == provider) {
        let value = passphrase_at(i, 1);
        out.try_reserve_exact(value.len()).ok()?;
        out.extend_from_slice(value);
    }
    Some(out)
}

fn passphrase_lock(take: bool) {
    xp_credential_lock(StoreKind::Passphrases as u32, take)
}

// Keep the temporary copy alive across growth, as in the native put.
unsafe fn replace_hash(index: Option<usize>, provider: &[u8], hash: &[u8]) {
    let kind = StoreKind::Passphrases;
    let mut slot = MaybeUninit::<[usize; 18]>::uninit();
    let p = slot.as_mut_ptr().cast();
    // SAFETY: the three strings stay stationary until both copies complete.

    xp_strings_init(p, 3);
    xp_strings_assign(p, 2, span(hash));
    if let Some(i) = index {
        xp_strings_assign(kind.data(), i * 2 + 1, xp_strings_read(p, 2));
    } else {
        xp_strings_assign(p, 0, span(provider));
        xp_strings_assign(p, 1, xp_strings_read(p, 2));
        kind.append(p);
    }
    xp_strings_drop(p, 3);
}

/// LCP_PASSPHRASES.put(provider, hash) for a non-empty hash.
pub(crate) fn put_passphrase(provider: &[u8], hash: &[u8]) -> bool {
    let count = StoreKind::Passphrases.count();
    let span = super::span;
    unsafe {
        if let Some(i) = (0..count).find(|&i| passphrase_at(i, 0) == provider) {
            if passphrase_at(i, 1) == hash {
                return true;
            }
            replace_hash(Some(i), provider, hash);
        } else {
            if count >= MAX_PROVIDERS {
                StoreKind::Passphrases.erase(0);
            }
            replace_hash(None, provider, hash);
        }
        save(PASSPHRASES, passphrase_lock, |json| {
            let root = JsonPath::root(c"passphrases");
            json.put(&root, JsonWrite::Array, 0);
            let mut scratch = Vec::new();
            for i in 0..StoreKind::Passphrases.count() {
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
            if !read_document(DEVICE.as_ptr(), p, storage.as_mut_ptr(), ops.as_mut_ptr()) {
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
        fn no_lock(_: bool) {}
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
// writes, with the real SD, codec and native allocation leaves, and compares
// every file with OPDS_TOKENS.put, LCP_PASSPHRASES.put and LcpDeviceStore.
#[cfg(feature = "app-test")]
mod host {
    use super::*;
    type Visit = unsafe extern "C" fn(*mut c_void, u32, Bytes);
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_opds_tokens_put(values: *const Bytes) -> bool {
        let f = |i| slice(*values.add(i));
        put_tokens(f(0), f(1), f(2), f(3))
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_opds_tokens_get(
        key: Bytes,
        ctx: *mut c_void,
        visit: Visit,
    ) -> bool {
        fixture::read_tokens(slice(key), |i, b| visit(ctx, i, span(b)))
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_passphrase_put(provider: Bytes, hash: Bytes) -> bool {
        put_passphrase(slice(provider), slice(hash))
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_passphrase_get(
        provider: Bytes,
        ctx: *mut c_void,
        visit: Visit,
    ) -> bool {
        passphrase(slice(provider)).is_some_and(|b| {
            visit(ctx, 0, span(&b));
            true
        })
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_lcp_device(
        id: Bytes,
        private: Bytes,
        ctx: *mut c_void,
        visit: Option<Visit>,
    ) -> bool {
        fixture::identity(
            slice(id),
            slice(private),
            visit.map(|v| move |i, b| v(ctx, i, b)),
        )
    }
    type CopyRow = extern "C" fn(TextPtr, usize, usize, *const Bytes) -> TextPtr;
    #[no_mangle]
    pub unsafe extern "C" fn xp_test_credential(
        op: fixture::Action,
        k: StoreKind,
        i: usize,
        f: usize,
        fields: *const Bytes,
        doc: Option<&JsonOps>,
        copy: CopyRow,
    ) -> Bytes {
        let field = |n| slice(*fields.add(n));
        let append = |p, n, cap| copy(p, n, cap, fields);
        fixture::run(op, k, i, f, doc, field, append)
    }
}
#[cfg(feature = "app-test")]
include!("../../../../../test/settings_store/browser.rs");
