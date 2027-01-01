//! TIMG1 can reset a hung executor, application, or painter. Feed from a
//! completed application frame, never from the clock interrupt.
use crust_drivers::restart::{Cause, Record};
use esp_hal::{
    peripherals::TIMG1,
    rtc_cntl::SocResetReason,
    time::Duration,
    timer::timg::{MwdtStage, TimerGroup, Wdt},
};
use portable_atomic::{AtomicU32, Ordering};

// Word zero commits the rest. On C3 an aligned word is the smallest
// atomic persistence unit. Check the complete record even after a soft reset.
#[cfg_attr(
    not(feature = "esp32c61"),
    esp_hal::ram(unstable(rtc_fast, persistent))
)]
// C61 lacks RTC fast RAM. Preserve only across software resets.
// SAFETY: runtime.x reserves these integer words outside the zeroed BSS.
#[cfg_attr(feature = "esp32c61", unsafe(link_section = ".boot_memo"))]
static RTC: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
static LAST: AtomicU32 = AtomicU32::new(0);
static PAINT_START: AtomicU32 = AtomicU32::new(0);

pub fn remember(record: Record) {
    let words = record.encode();
    RTC[0].store(0, Ordering::SeqCst);
    for i in 1..5 {
        RTC[i].store(words[i], Ordering::Relaxed);
    }
    RTC[0].store(words[0], Ordering::Release);
}

pub fn previous() -> Option<Record> {
    use SocResetReason::CoreMwdt1;
    #[cfg(not(feature = "esp32s3"))]
    use SocResetReason::Cpu0Mwdt1;
    #[cfg(feature = "esp32s3")]
    use SocResetReason::CpuMwdt1 as Cpu0Mwdt1;
    let record = if matches!(esp_hal::system::reset_reason(), Some(CoreMwdt1 | Cpu0Mwdt1)) {
        let timeout = Record {
            cause: Cause::Watchdog,
            location: 0,
            line: 0,
        };
        remember(timeout);
        timeout
    } else {
        Record::decode(core::array::from_fn(|i| RTC[i].load(Ordering::Acquire)))?
    };
    LAST.store(record.cause as u32, Ordering::Release);
    Some(record)
}

pub fn stored() {
    RTC[0].store(0, Ordering::Release);
}

#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn crust_boot_crash() -> bool {
    LAST.load(Ordering::Acquire) != 0
}

#[unsafe(no_mangle)]
extern "C" fn board_panic_reason() -> *const core::ffi::c_char {
    match LAST.load(Ordering::Acquire) {
        1 => Cause::Panic.text(),
        2 => Cause::Abort.text(),
        3 => Cause::Watchdog.text(),
        _ => c"",
    }
    .as_ptr()
}

// The hardware task takes the watchdog back when there can be no more
// application frames. A held Power key may delay sleep indefinitely.
static WATCHDOG: critical_section::Mutex<core::cell::RefCell<Option<Wdt<TIMG1<'static>>>>> =
    critical_section::Mutex::new(core::cell::RefCell::new(None));

pub fn arm(timer: TIMG1<'static>) {
    let mut wdt = TimerGroup::new(timer).wdt;
    wdt.set_timeout(MwdtStage::Stage0, Duration::from_secs(45));
    // enable sets stage 0 to system reset and stages 1..3 to off.
    wdt.enable();
    wdt.feed();
    critical_section::with(|cs| WATCHDOG.borrow(cs).replace(Some(wdt)));
}

pub fn disarm() {
    if let Some(mut wdt) = critical_section::with(|cs| WATCHDOG.borrow(cs).take()) {
        wdt.disable();
    }
}

#[cfg(feature = "picco")]
pub use frame_completed as progress;

pub fn frame_completed() {
    let since = PAINT_START.load(Ordering::Acquire);
    if since == 0 || super::millis().wrapping_sub(since) < 45000 {
        critical_section::with(|cs| {
            if let Some(wdt) = WATCHDOG.borrow(cs).borrow_mut().as_mut() {
                wdt.feed();
            }
        });
    }
}
pub fn painting(active: bool) {
    PAINT_START.store(
        if active { super::millis().max(1) } else { 0 },
        Ordering::Release,
    );
}

#[cfg(feature = "ui_oracle")]
#[unsafe(no_mangle)]
static CRUST_FAULT: AtomicU32 = AtomicU32::new(0);

#[cfg(feature = "ui_oracle")]
pub fn exercise() {
    match CRUST_FAULT.load(Ordering::Relaxed) {
        1 => loop {
            core::hint::spin_loop();
        },
        2 => panic!("oracle panic"),
        _ => (),
    }
}
