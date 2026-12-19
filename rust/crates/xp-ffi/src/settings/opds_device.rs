//! Borrow the existing native server vector and file mutex for one operation.
//! No row loan crosses a mutation. The file and scratch objects are constructed
//! in their final storage and destroyed before it leaves scope.
use super::{wifi::XP_WIFI_STORAGE, *};
extern crate alloc;
use alloc::vec::Vec;

type Ptr = *mut c_void;
#[repr(C)]
pub(crate) struct Physical {
    lock: unsafe extern "C" fn(bool),
    exists: unsafe extern "C" fn() -> bool,
    read: unsafe extern "C" fn(Ptr) -> Bytes,
    write: unsafe extern "C" fn(Ptr) -> bool,
    init: unsafe extern "C" fn(Ptr),
    destroy: unsafe extern "C" fn(Ptr),
    pub(crate) count: unsafe extern "C" fn() -> usize,
    pub(crate) field: unsafe extern "C" fn(usize, u32) -> Bytes,
    set: unsafe extern "C" fn(Ptr, usize, u32, Bytes),
    clear: unsafe extern "C" fn(),
    reserve: unsafe extern "C" fn(usize),
    reset: unsafe extern "C" fn(Ptr),
    append: unsafe extern "C" fn(Ptr),
    erase: unsafe extern "C" fn(usize),
    pub(crate) folder: unsafe extern "C" fn() -> *mut [u8; 64],
    pub(crate) format: unsafe extern "C" fn() -> *mut u8,
    resave_failed: unsafe extern "C" fn(),
    pub(crate) init_visit: unsafe extern "C" fn(Ptr),
    pub(crate) destroy_visit: unsafe extern "C" fn(Ptr),
    pub(crate) lock_visit: unsafe extern "C" fn(Ptr, bool),
    pub(crate) failed: unsafe extern "C" fn(i32, bool),
}
extern "C" {
    pub(crate) static XP_OPDS_STORAGE: Physical;
}
use XP_OPDS_STORAGE as IO;
pub(crate) struct Servers(Ptr);
pub(crate) struct Buffer(Ptr);
#[derive(Default)]
pub(crate) struct Scratch(Vec<u8>);

pub(crate) type Device = Store<Servers, Scratch, Buffer>;
pub(crate) fn with_store<T>(f: impl FnOnce(&mut Device) -> T) -> T {
    let mut row = MaybeUninit::<[usize; 48]>::uninit();
    let mut bytes = MaybeUninit::<[usize; 8]>::uninit();
    let p = row.as_mut_ptr().cast();
    unsafe {
        (IO.init)(p);
        let result = f(&mut Store {
            vector: Servers(p),
            codec: Scratch(Vec::new()),
            file: Buffer(bytes.as_mut_ptr().cast()),
        });
        (IO.destroy)(p);
        result
    }
}
impl Vector for Servers {
    fn count(&self) -> usize {
        unsafe { (IO.count)() }
    }
    fn field(&self, i: usize, f: usize) -> &[u8] {
        unsafe { slice((IO.field)(i, f as u32)) }
    }
    fn set(&mut self, i: usize, f: usize, s: &[u8]) {
        unsafe { (IO.set)(self.0, i, f as u32, span(s)) }
    }
    fn clear(&mut self) {
        unsafe { (IO.clear)() }
    }
    fn reserve(&mut self, n: usize) {
        unsafe { (IO.reserve)(n) }
    }
    fn reset(&mut self) {
        unsafe { (IO.reset)(self.0) }
    }
    fn append(&mut self) {
        unsafe { (IO.append)(self.0) }
    }
    fn erase(&mut self, i: usize) {
        unsafe { (IO.erase)(i) }
    }
    fn diagnostic(&mut self, _: u32, _: usize) {}
}
impl File for Buffer {
    fn lock(&mut self, take: bool) {
        unsafe {
            (IO.lock)(take);
            if take {
                (XP_WIFI_STORAGE.init)(self.0)
            }
        }
    }
    fn exists(&self) -> bool {
        unsafe { (IO.exists)() }
    }
    fn read(&mut self) -> &[u8] {
        unsafe { slice((IO.read)(self.0)) }
    }
    fn begin_output(&mut self) {}
    fn append(&mut self, b: &[u8]) -> bool {
        unsafe { (XP_WIFI_STORAGE.append)(self.0, b.as_ptr(), b.len()) }
    }
    fn mkdir(&mut self) {
        unsafe { (XP_WIFI_STORAGE.mkdir)() }
    }
    fn write(&mut self) -> bool {
        unsafe { (IO.write)(self.0) }
    }
    fn close(&mut self) {
        unsafe { (XP_WIFI_STORAGE.destroy)(self.0) }
    }
    fn failed_resave(&mut self) {
        unsafe { (IO.resave_failed)() }
    }
}
impl Codec for Scratch {
    fn key(&self) -> [u8; 6] {
        unsafe { *(XP_WIFI_STORAGE.key)().cast() }
    }
    fn base64_decode(&mut self, b: &[u8]) -> Option<&mut [u8]> {
        self.0.clear();
        let mut n = 0;
        unsafe {
            let decode = XP_WIFI_STORAGE.decode;
            if !matches!(
                decode(ptr::null_mut(), 0, &mut n, b.as_ptr(), b.len()),
                0 | -42
            ) || self.0.try_reserve_exact(n).is_err()
            {
                return None;
            }
            if decode(self.0.as_mut_ptr(), n, &mut n, b.as_ptr(), b.len()) != 0 {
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
