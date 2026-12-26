//! Owned credential rows and the device adapters for a catalog visit.
use super::*;
extern crate alloc;
use alloc::vec::Vec;

type Ptr = *mut c_void;
unsafe extern "C" {
    pub(super) safe fn xp_servers_resave_failed();
    pub(crate) fn xp_servers_folder() -> *mut [u8; 64];
    pub(crate) fn xp_servers_format() -> *mut u8;
    pub(crate) fn xp_servers_init_visit(p: Ptr);
    pub(crate) fn xp_servers_destroy_visit(p: Ptr);
    pub(crate) fn xp_servers_lock_visit(p: Ptr, take: bool);
    pub(crate) safe fn xp_servers_failed(index: i32, remove: bool);
}
pub(crate) fn xp_servers_count() -> usize {
    StoreKind::Opds.count()
}
pub(crate) fn xp_servers_field(i: usize, f: u32) -> Bytes {
    StoreKind::Opds.field(i, f as usize)
}

pub(crate) struct Buffer(Ptr, StoreKind);
#[derive(Default)]
pub(crate) struct Scratch(Vec<u8>, bool);

pub(crate) struct MemoryError;

pub(crate) fn reload() -> Result<bool, MemoryError> {
    with_store(|s| {
        let ok = s.reload();
        if s.codec.refused() {
            Err(MemoryError)
        } else {
            Ok(ok)
        }
    })
}

pub(crate) type Device<'a> = Store<Pending<'a>, Scratch, Buffer>;
pub(crate) fn with_store<T>(f: impl FnOnce(&mut Device<'_>) -> T) -> T {
    visit(StoreKind::Opds, f)
}
pub(super) fn visit<T>(kind: StoreKind, f: impl FnOnce(&mut Device<'_>) -> T) -> T {
    let row = UnsafeCell::new(MaybeUninit::uninit());
    let mut bytes = MaybeUninit::<[usize; 8]>::uninit();
    let mut store = Store {
        vector: Pending::new(kind, &row),
        codec: Scratch::default(),
        file: Buffer(bytes.as_mut_ptr().cast(), kind),
    };
    f(&mut store)
}
// Native strings are constructed at their final address, including the
// scratch strings. Neither the slot nor a field borrow escapes this call.
type Slot = MaybeUninit<[usize; 48]>;
pub(crate) struct Pending<'a> {
    pub(super) kind: StoreKind,
    pub(super) slot: Option<&'a UnsafeCell<Slot>>,
}
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some(slot) = &mut self.slot {
            // SAFETY: new initialized exactly this many strings in the slot.
            unsafe { xp_strings_drop(slot.get().cast(), self.kind.width()) }
        }
    }
}
impl<'a> Pending<'a> {
    pub(super) fn new(kind: StoreKind, slot: &'a UnsafeCell<Slot>) -> Self {
        // SAFETY: width <= 8. The native size and alignment are asserted.
        unsafe { xp_strings_init(slot.get().cast(), kind.width()) };
        Self {
            kind,
            slot: Some(slot),
        }
    }
    pub(super) fn ptr(&self) -> TextPtr {
        self.slot
            .as_ref()
            .map_or(ptr::null_mut(), |s| s.get().cast())
    }
}
impl Vector for Pending<'_> {
    fn kind(&self) -> StoreKind {
        self.kind
    }
    fn count(&self) -> usize {
        self.kind.count()
    }
    fn field(&self, i: usize, f: usize) -> &[u8] {
        // SAFETY: indices refer to the loaded prefix or this live scratch.
        unsafe {
            slice(if i == usize::MAX {
                xp_strings_read(self.ptr(), f)
            } else {
                self.kind.field(i, f)
            })
        }
    }
    fn set(&mut self, i: usize, f: usize, s: &[u8]) {
        let (p, offset) = if i == usize::MAX {
            (self.ptr(), f)
        } else {
            (self.kind.data(), i * self.kind.width() + f)
        };
        // SAFETY: only initialized fields are assigned, with disjoint input.
        unsafe { xp_strings_assign(p, offset, span(s)) }
    }
    fn clear(&mut self) {
        self.kind.clear()
    }
    fn reserve(&mut self, n: usize) {
        self.kind.reserve(n)
    }
    fn reset(&mut self) {
        // SAFETY: the slot stays stationary and contains no outstanding loans.
        unsafe {
            xp_strings_drop(self.ptr(), self.kind.width());
            xp_strings_init(self.ptr(), self.kind.width());
        }
    }
    fn append(&mut self) {
        self.kind.append(self.ptr())
    }
    fn erase(&mut self, i: usize) {
        self.kind.erase(i)
    }
    fn diagnostic(&mut self, _: u32, _: usize) {}
}
impl File for Buffer {
    fn decoded(&mut self, valid: bool) {
        BLOCKED.store(!valid, Relaxed)
    }
    fn writable(&self) -> bool {
        !matches!(self.1, StoreKind::Opds) || !BLOCKED.load(Relaxed)
    }
    fn lock(&mut self, take: bool) {
        xp_credential_lock(self.1 as u32, take);
        if take {
            // SAFETY: with_store lends the slot until the paired close.
            unsafe { xp_store_init(self.0) }
        }
    }
    fn exists(&self) -> bool {
        unsafe { xp_store_exists(self.1.path().as_ptr()) }
    }
    fn read(&mut self) -> &[u8] {
        unsafe { slice(xp_store_read(self.1.path().as_ptr(), self.0)) }
    }
    fn begin_output(&mut self) {}
    fn append(&mut self, b: &[u8]) -> bool {
        unsafe { xp_store_append(self.0, b.as_ptr(), b.len()) }
    }
    fn mkdir(&mut self) {
        xp_store_mkdir()
    }
    fn write(&mut self) -> bool {
        unsafe { xp_store_write(self.1.path().as_ptr(), self.0) }
    }
    fn close(&mut self) {
        unsafe { xp_store_destroy(self.0) }
    }
    fn failed_resave(&mut self) {
        xp_servers_resave_failed()
    }
}
impl Scratch {
    fn reserve_decode(&mut self, status: i32, n: usize) -> Option<()> {
        if !matches!(status, 0 | -42) {
            return None;
        }
        if self.0.try_reserve_exact(n).is_err() {
            self.1 = true;
            return None;
        }
        Some(())
    }
}

impl Codec for Scratch {
    fn refused(&self) -> bool {
        self.1
    }
    fn key(&self) -> [u8; 6] {
        unsafe { *xp_store_key().cast() }
    }
    fn base64_decode(&mut self, b: &[u8]) -> Option<&mut [u8]> {
        self.0.clear();
        let mut n = 0;
        // SAFETY: query with null output first. Only publish initialized
        // bytes after reserving the full size and decoding successfully.
        unsafe {
            self.reserve_decode(
                xp_store_decode_base64(ptr::null_mut(), 0, &mut n, b.as_ptr(), b.len()),
                n,
            )?;
            if xp_store_decode_base64(self.0.as_mut_ptr(), n, &mut n, b.as_ptr(), b.len()) != 0 {
                return None;
            }
            self.0.set_len(n);
        }
        Some(&mut self.0)
    }
    fn encode(&mut self, plain: &[u8]) -> Option<&[u8]> {
        // Same six-byte device key, 48-byte chunks and mbedTLS encoder as Wi-Fi.
        unsafe { super::wifi::encode(plain, &mut self.0) }.then_some(&self.0)
    }
}

// Host oracle enters the device adapters, including the real SD and codec
// leaves. The array is borrowed only until put_fields returns.
#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_opds_reload() -> bool {
    with_store(|s| s.reload())
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_opds_put(index: usize, values: *const Bytes) -> bool {
    with_store(|s| {
        s.put_fields((index != usize::MAX).then_some(index), |f| {
            slice(*values.add(f))
        })
    })
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_opds_remove(index: usize) -> bool {
    with_store(|s| s.remove(index))
}
