//! Each prepare constructs its context in the caller's aligned scratch.
//! Existing progress slots borrow the stable session only until destroy.
use super::*;
use crate::{ota, ui_updates::firmware::*, web_jobs::flash};
extern "C" {
    fn xp_update_check(c: Raw, storage: Raw, job: *mut ReleaseCheck);
    fn xp_update_install(
        c: Raw,
        storage: Raw,
        job: *mut ReleaseInstall,
        progress: unsafe extern "C" fn(Raw),
        owner: Raw,
    );
    fn xp_update_end_ota(storage: Raw);
    fn xp_update_newer(c: Raw) -> bool;
    fn xp_update_sizes(c: Raw, done: *mut u32, total: *mut u32);
    fn xp_update_probe(storage: Raw, path: *const u8, size: *mut u32) -> bool;
    pub(super) fn xp_update_end_probe(storage: Raw);
    fn xp_update_partition() -> u32;
    fn xp_update_validation(storage: Raw, job: *mut ImageValidation, path: *const u8, limit: u32);
    fn xp_update_write(
        storage: Raw,
        job: *mut ImageWrite,
        path: *const u8,
        progress: unsafe extern "C" fn(usize, usize, Raw),
        owner: Raw,
    );
    fn xp_update_end_flash(storage: Raw);
    fn xp_update_cache_open(storage: Raw) -> bool;
    fn xp_update_cache_next(storage: Raw, name: *mut u8, cache: *mut bool) -> bool;
    fn xp_update_cache_remove(name: *const u8) -> bool;
    fn xp_update_cache_close(storage: Raw, c: Raw, ok: u32, failed: u32);
}
struct Probe(MaybeUninit<[u64; 4]>);
impl Drop for Probe {
    fn drop(&mut self) {
        unsafe { xp_update_end_probe(self.0.as_mut_ptr().cast()) }
    }
}
impl Screen {
    pub(super) fn raw(&self) -> Raw {
        ptr::from_ref(self).cast_mut().cast()
    }
    pub(super) fn sizes(&self) -> (u32, u32) {
        let (mut n, mut total) = (0, 0);
        unsafe { xp_update_sizes(self.canvas, &mut n, &mut total) }
        (n, total)
    }
    pub(super) fn newer(&self) -> bool {
        unsafe { xp_update_newer(self.canvas) }
    }
    #[inline(never)]
    pub(super) fn check(&self) -> u32 {
        unsafe {
            let mut storage = MaybeUninit::<[usize; 7]>::uninit();
            let p = storage.as_mut_ptr().cast();
            let mut job = MaybeUninit::uninit();
            xp_update_check(self.canvas, p, job.as_mut_ptr());
            let j = job.assume_init_mut();
            j.api.fetch = Some(super::super::catalog::shell::transfer::ota_fetch);
            let result = ota::xp_ota_check(j.state, &j.api, j.current);
            xp_update_end_ota(p);
            result
        }
    }
    #[inline(never)]
    pub(super) fn install_job(&self) -> u32 {
        unsafe {
            unsafe extern "C" fn progress(raw: Raw) {
                let s = &*raw.cast::<Screen>();
                let (n, total) = s.sizes();
                s.progress(n, total)
            }
            let mut storage = MaybeUninit::<[usize; 7]>::uninit();
            let p = storage.as_mut_ptr().cast();
            let mut job = MaybeUninit::uninit();
            xp_update_install(self.canvas, p, job.as_mut_ptr(), progress, self.raw());
            let j = job.assume_init_mut();
            j.api.fetch = Some(super::super::catalog::shell::transfer::ota_fetch);
            let result = ota::xp_ota_install(j.state, &j.api);
            xp_update_end_ota(p);
            result
        }
    }
    #[cfg_attr(target_os = "none", cfg(not(feature = "board-card")), inline(never))]
    pub(super) fn validate(&self, path: &Text) -> Result<u32, u16> {
        unsafe {
            let path = path.wire().data;
            let mut probe = Probe(MaybeUninit::uninit());
            let mut size = 0;
            if !xp_update_probe(probe.0.as_mut_ptr().cast(), path, &mut size) {
                return Err(STR_FIRMWARE_FILE_OPEN_FAILED);
            }
            let limit = xp_update_partition();
            if limit == 0 {
                return Err(STR_INVALID_FIRMWARE);
            }
            if size > limit {
                return Err(STR_FIRMWARE_TOO_LARGE);
            }
            let mut storage = MaybeUninit::<[u64; 24]>::uninit();
            let p = storage.as_mut_ptr().cast();
            let mut job = MaybeUninit::uninit();
            xp_update_validation(p, job.as_mut_ptr(), path, limit);
            let j = job.assume_init_ref();
            let result = flash::xp_flash_validate(&j.api, j.limit);
            xp_update_end_flash(p);
            match result {
                0 => Ok(size),
                2 => Err(STR_FIRMWARE_TOO_SMALL),
                3 => Err(STR_FIRMWARE_TOO_LARGE),
                8 | 9 => Err(STR_FIRMWARE_WRONG_DEVICE),
                _ => Err(STR_INVALID_FIRMWARE),
            }
        }
    }
    #[cfg_attr(target_os = "none", cfg(not(feature = "board-card")), inline(never))]
    pub(super) fn write_job(&self, path: &Text) -> u32 {
        unsafe {
            unsafe extern "C" fn progress(done: usize, total: usize, raw: Raw) {
                (&*raw.cast::<Screen>()).progress(done as u32, total as u32)
            }
            let mut storage = MaybeUninit::<[u64; 24]>::uninit();
            let p = storage.as_mut_ptr().cast();
            let mut job = MaybeUninit::uninit();
            xp_update_write(p, job.as_mut_ptr(), path.wire().data, progress, self.raw());
            let j = job.assume_init_ref();
            // The removable card can change during confirmation. Never reuse validation.
            let result = flash::xp_flash_run(&j.api, false, &j.boot);
            xp_update_end_flash(p);
            result
        }
    }
    #[inline(never)]
    pub(super) fn clear_cache(&self) -> bool {
        unsafe {
            let mut root = Probe(MaybeUninit::uninit());
            let p = root.0.as_mut_ptr().cast();
            if !xp_update_cache_open(p) {
                return false;
            }
            let (mut ok, mut failed, mut cache) = (0, 0, false);
            let mut name = [0; 128];
            while xp_update_cache_next(p, name.as_mut_ptr(), &mut cache) {
                if cache {
                    if xp_update_cache_remove(name.as_ptr()) {
                        ok += 1
                    } else {
                        failed += 1
                    }
                }
            }
            let _guard = self.lock();
            xp_update_cache_close(p, self.canvas, ok, failed);
            true
        }
    }
}

// The bare board owns the image stream, validation and slot commit.
// These two calls replace the IDF scratch objects only on that target.
#[cfg(all(feature = "board-card", target_os = "none"))]
#[path = "../../../../../../firmware/crates/application/card.rs"]
mod card;
