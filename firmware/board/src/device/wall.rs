//! Unix epoch synchronized by the RTC and the application's trusted floor.
//! A 64-bit boot timer keeps wall time continuous across millis wraparound.
use core::cell::Cell;
use critical_section::Mutex;

static OFFSET: Mutex<Cell<i64>> = Mutex::new(Cell::new(0));

#[unsafe(no_mangle)]
extern "C" fn board_wall_time() -> i64 {
    critical_section::with(|cs| OFFSET.borrow(cs).get() + super::esp_timer_get_time()) / 1_000_000
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn board_set_wall_time(seconds: i64) {
    if let Some(us) = seconds.checked_mul(1_000_000) {
        critical_section::with(|cs| {
            OFFSET
                .borrow(cs)
                .set(us.saturating_sub(super::esp_timer_get_time()))
        });
    }
}
