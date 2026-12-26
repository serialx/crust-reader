// SAFETY(unsafe_code): the renderer fills caller storage and the HAL formats the clock into a fixed buffer.
//! Layout is frozen before a band render. Only an accepted frame samples the sensors.
use super::abi::XpEpubLeaves;
#[cfg(not(feature = "app-test"))]
use {super::abi::StatusPhase, xp_ui::reader::status::Facts};

#[cfg(not(feature = "app-test"))]
unsafe extern "C" {
    safe fn xp_reader_shared_back() -> bool;
    safe fn xp_reader_status_offset() -> i32;
    fn xp_reader_format_clock(clock: *mut u8, twelve_hour: bool) -> bool;
    safe fn xp_reader_battery() -> u16;
    safe fn xp_reader_charging() -> bool;
}

#[cfg(not(feature = "app-test"))]
pub(super) fn shared_back() -> bool {
    xp_reader_shared_back()
}

impl XpEpubLeaves {
    pub(super) fn read_margins(&self, margins: &mut [i32; 4]) {
        // SAFETY: the renderer fills four oriented margins synchronously.
        unsafe { (self.render_margins)(margins.as_mut_ptr()) };
        #[cfg(not(feature = "app-test"))]
        {
            margins[2] -= xp_reader_status_offset();
        }
    }

    /// The caller provides writable storage, already initialized for a commit.
    #[cfg(not(feature = "app-test"))]
    pub(in crate::app) unsafe fn sample_status_facts(&self, out: *mut Facts, phase: StatusPhase) {
        use StatusPhase::*;
        if matches!(phase, Live | Prepare) {
            // SAFETY: captureStatusLayout initializes every field in caller storage.
            unsafe { (self.status_facts)(out, phase) };
            if matches!(phase, Prepare) {
                return;
            }
        }
        // SAFETY: live capture or the earlier prepare initialized this exclusive slot.
        let facts = unsafe { &mut *out };
        // XTC samples the battery first. EPUB and Settings sample the clock first.
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if matches!(phase, XtcCommit) {
            battery(facts);
            return clock(facts);
        }
        clock(facts);
        battery(facts);
    }
}

#[cfg(not(feature = "app-test"))]
fn clock(facts: &mut Facts) {
    facts.clock_valid = u8::from(
        facts.clock_mode != 0 && facts.clock_available != 0 &&
        // SAFETY: the HAL writes at most nine bytes and retains no pointer.
        unsafe { xp_reader_format_clock(facts.clock.as_mut_ptr(), facts.clock_12h != 0) },
    );
}

#[cfg(not(feature = "app-test"))]
fn battery(facts: &mut Facts) {
    if facts.show_battery != 0 {
        facts.battery_percent = xp_reader_battery();
        facts.charging = u8::from(xp_reader_charging());
    }
}
