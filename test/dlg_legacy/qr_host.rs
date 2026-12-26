#![forbid(unsafe_code)]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub struct Resources;
pub const MEMORY_DEFAULT: u8 = 0;
pub static RESOURCES: Resources = Resources;
pub static REFUSE: AtomicBool = AtomicBool::new(false);
pub static REQUEST: AtomicUsize = AtomicUsize::new(0);
pub static LOGGED: AtomicUsize = AtomicUsize::new(0);
pub struct Buffer {
    storage: Vec<u8>,
    ptr: *mut u8,
}
impl Buffer {
    pub fn new(n: usize) -> Self {
        let mut storage = vec![0xa5; n];
        let ptr = storage.as_mut_ptr();
        Self { storage, ptr }
    }
    pub fn allocate(_: &Resources, domain: u8, n: usize) -> Option<Self> {
        assert_eq!(domain, MEMORY_DEFAULT);
        REQUEST.store(n, Relaxed);
        (!REFUSE.load(Relaxed)).then(|| Self::new(n))
    }
    pub fn as_ptr(&self) -> *mut u8 {
        self.ptr
    }
    pub fn len(&self) -> usize {
        self.storage.len()
    }
    pub fn take(self) -> Vec<u8> {
        self.storage
    }
}
