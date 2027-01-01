// Compiled in xp_ffi::app::updates::jobs only for the bare board.
#[cfg(target_os = "none")]
extern "C" {
    fn xp_update_from_card(
        path: *const u8,
        progress: Option<unsafe extern "C" fn(usize, usize, Raw)>,
        owner: Raw,
    ) -> u32;
}

#[cfg(target_os = "none")]
impl Screen {
    pub(super) fn validate(&self, path: &Text) -> Result<u32, u16> {
        let path = path.wire().data;
        let mut probe = Probe(MaybeUninit::uninit());
        let mut size = 0;
        // SAFETY: probe lends aligned scratch. Drop closes it on every path.
        if !unsafe { xp_update_probe(probe.0.as_mut_ptr().cast(), path, &mut size) } {
            return Err(STR_FIRMWARE_FILE_OPEN_FAILED);
        }
        // SAFETY: reads the already-bound layout without retaining pointers.
        let limit = unsafe { xp_update_partition() };
        if limit == 0 {
            return Err(STR_INVALID_FIRMWARE);
        }
        if size > limit {
            return Err(STR_FIRMWARE_TOO_LARGE);
        }
        // SAFETY: the picker lends path for one synchronous validation.
        match unsafe { xp_update_from_card(path, None, ptr::null_mut()) } {
            0 => Ok(size),
            1 => Err(STR_FIRMWARE_FILE_OPEN_FAILED),
            2 => Err(STR_FIRMWARE_TOO_SMALL),
            3 => Err(STR_FIRMWARE_TOO_LARGE),
            8 | 9 => Err(STR_FIRMWARE_WRONG_DEVICE),
            _ => Err(STR_INVALID_FIRMWARE),
        }
    }

    pub(super) fn write_job(&self, path: &Text) -> u32 {
        unsafe extern "C" fn progress(done: usize, total: usize, raw: Raw) {
            // SAFETY: the synchronous install below lends the screen.
            let screen = unsafe { &*raw.cast::<Screen>() };
            screen.progress(done as u32, total as u32);
        }
        // SAFETY: the board invokes progress only during this call on
        // the application thread. The installer verifies a fresh open.
        unsafe { xp_update_from_card(path.wire().data, Some(progress), self.raw()) }
    }
}
