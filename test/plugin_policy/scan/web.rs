// SAFETY(unsafe_code): J5G callback fixtures in test/web_wire/Production.cpp.
use super::*;
use crate::plugin::scan_oracle::{xp_plugin_scan, Locations};
use crate::plugin::xp_plugin_discoverable;
use core::mem::MaybeUninit;
unsafe extern "C" {
    fn xp_web_plugins_new() -> *mut c_void;
    fn xp_web_plugins_delete(entries: *mut c_void);
    fn xp_web_scan_begin(entries: *mut c_void, roots: *const *const c_char, ops: *mut Locations);
    fn xp_web_scan_finish(entries: *mut c_void) -> usize;
    fn xp_web_scan_sample(entries: *mut c_void, index: usize, out: *mut plugins::Entry) -> bool;
    fn xp_web_scan_keep(entries: *mut c_void, to: usize, from: usize);
    fn xp_web_manifest(entries: *mut c_void, path: *const c_char, limit: usize) -> Span;
}
pub(super) unsafe extern "C" fn scan(p: *mut c_void) -> usize {
    if !xp_web_plugins_enabled() {
        return 0;
    }
    let holder = context(p).physical;
    let mut ops = MaybeUninit::uninit();
    xp_web_scan_begin(holder, xp_plugin_roots.0.as_ptr(), ops.as_mut_ptr());
    xp_plugin_scan(ops.as_ptr(), false);
    let mut kept = 0;
    for index in 0..xp_web_scan_finish(holder) {
        let mut entry = MaybeUninit::uninit();
        let quarantined = xp_web_scan_sample(holder, index, entry.as_mut_ptr());
        let entry = entry.assume_init();
        if xp_plugin_discoverable(quarantined, entry.js, entry.device, entry.manifest) {
            if kept != index {
                xp_web_scan_keep(holder, kept, index)
            }
            kept += 1;
        }
    }
    kept
}
pub(super) unsafe extern "C" fn entry(p: *mut c_void, i: usize, out: *mut plugins::Entry) {
    xp_web_scan_sample(context(p).physical, i, out);
}
pub(super) unsafe extern "C" fn manifest(p: *mut c_void, path: *const c_char) -> Span {
    let limit = if !path.is_null() && CStr::from_ptr(path).to_bytes().ends_with(b"/manifest.json") {
        65536
    } else {
        8192
    };
    xp_web_manifest(context(p).physical, path, limit)
}
impl Context<'_> {
    pub(in crate::web::server) fn plugins(&mut self, route: u32) {
        if route == 0 {
            self.physical = unsafe { xp_web_plugins_new() };
            if self.physical.is_null() {
                self.send(503, b"application/json", br#"{"error":"out of memory"}"#);
                return;
            }
        }
        unsafe { plugins::xp_web_plugins(self.ptr(), &plugins(), route) };
        if route == 0 {
            unsafe { xp_web_plugins_delete(self.physical) };
            self.physical = ptr::null_mut()
        }
    }
}
