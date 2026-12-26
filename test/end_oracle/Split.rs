// SAFETY(unsafe_code): The live split-store fixture calls the native test driver with a static path and holds the store loan until release.
// STORE2 B uses an opaque document loan in place of the J5a callback.
// Only the read outcome crosses this fixture. No card or JSON is needed.
mod wire {
    pub type Storage = [usize; 40];
    pub fn xp_store_input_close(_: *mut Storage) {}
}

type JsonOps = [usize; 0];
unsafe extern "C" {
    safe fn xp_credential_lock(kind: u32, take: bool);
    safe fn test_migration(kind: u32) -> i32;
    safe fn test_rewrite(kind: u32) -> bool;
    safe fn xp_servers_resave_failed();
    fn xp_store_acquire(store: *mut NativeStore);
    fn xp_store_release(store: *mut NativeStore, ok: bool) -> bool;
    fn test_read(path: *const core::ffi::c_char) -> bool;
}

fn xp_store_init(_: *mut c_void) {}
fn xp_store_destroy(_: *mut c_void) {}
fn read_document(
    path: *const core::ffi::c_char,
    _: *mut c_void,
    _: *mut wire::Storage,
    _: *mut JsonOps,
) -> bool {
    // SAFETY: the synchronous caller provides a static path.
    unsafe { test_read(path) }
}
