//! One per-device cache. No storage errors other than a missing entry permit generation.

type Bytes = [u8; 32];

use crate::settings::{
    xp_secret_close, xp_secret_commit, xp_secret_lock, xp_secret_open, xp_secret_random,
    xp_secret_read, xp_secret_unavailable, xp_secret_unlock, xp_secret_write,
};

struct Handle(u32);
impl Drop for Handle {
    fn drop(&mut self) {
        xp_secret_close(self.0);
    }
}

fn load(bytes: &mut Bytes) -> bool {
    let mut handle = 0;
    if !xp_secret_open(&mut handle) {
        return false;
    }
    let handle = Handle(handle);
    let mut size = 0;
    match xp_secret_read(handle.0, bytes, &mut size) {
        0 => size == bytes.len(),
        1 => {
            xp_secret_random(bytes);
            xp_secret_write(handle.0, bytes) && xp_secret_commit(handle.0)
        }
        _ => false,
    }
}

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: with_cache constructs one guard after acquiring the mutex.
        xp_secret_unlock();
    }
}

pub(crate) fn with_cache<T>(use_cache: impl FnOnce(&mut Bytes, &mut bool) -> T) -> T {
    // Keep the flag with other byte-sized statics, avoiding padding on the cache.
    static mut BYTES: Bytes = [0; 32];
    static mut LOADED: bool = false;
    xp_secret_lock();
    let _guard = Guard;
    let bytes = &raw mut BYTES;
    let loaded = &raw mut LOADED;
    // SAFETY: both exclusive loans end before unlock and cannot escape the closure.
    unsafe { use_cache(&mut *bytes, &mut *loaded) }
}

pub(crate) fn copy(out: &mut Bytes, unavailable: impl FnOnce()) -> bool {
    with_cache(|bytes, loaded| {
        if !*loaded {
            *loaded = load(bytes);
        }
        if *loaded {
            *out = *bytes;
        } else {
            unavailable();
        }
        *loaded
    })
}

// Native book key operations report failure while still holding the lock.
#[no_mangle]
pub extern "C" fn xp_hal_secret(out: Option<&mut Bytes>) -> bool {
    out.is_some_and(|out| copy(out, || xp_secret_unavailable()))
}
