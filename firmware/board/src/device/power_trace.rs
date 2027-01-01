//! Count exits from the scheduler's WFI, without adding a polling task.
//! Sample before servicing the interrupt. The scheduler need not return
//! to the same idle context after dispatch.
use core::cell::Cell;
use critical_section::Mutex;
use esp_hal::{
    interrupt::{InterruptStatus, wait_for_interrupt},
    peripherals::Interrupt::*,
};

#[derive(Clone, Copy, Default)]
struct Counts {
    timer: u32,
    adc: u32,
    gauge: u32,
    spi: u32,
    gpio: u32,
    usb: u32,
    radio: u32,
    other: u32,
    scans: u32,
    frames: u32,
    delays: u32,
}

static COUNTS: Mutex<Cell<Counts>> = Mutex::new(Cell::new(Counts::ZERO));
impl Counts {
    const ZERO: Self = Self {
        timer: 0,
        adc: 0,
        gauge: 0,
        spi: 0,
        gpio: 0,
        usb: 0,
        radio: 0,
        other: 0,
        scans: 0,
        frames: 0,
        delays: 0,
    };
}

fn update(f: impl FnOnce(&mut Counts)) {
    critical_section::with(|cs| {
        let cell = COUNTS.borrow(cs);
        let mut value = cell.get();
        f(&mut value);
        cell.set(value);
    });
}

pub extern "C" fn idle() -> ! {
    loop {
        // Keep MIE clear until the pending source has been counted. RISC-V
        // WFI resumes on a locally enabled interrupt even with MIE clear.
        riscv::interrupt::free(|| {
            wait_for_interrupt();
            let pending = InterruptStatus::is_pending;
            update(|c| {
                if pending(TG0_T0_LEVEL) {
                    c.timer += 1;
                } else if pending(APB_ADC) {
                    c.adc += 1;
                } else if pending(I2C_EXT0) {
                    c.gauge += 1;
                } else if pending(SPI2) {
                    c.spi += 1;
                } else if pending(GPIO) {
                    c.gpio += 1;
                } else if pending(USB_DEVICE) {
                    c.usb += 1;
                } else if pending(WIFI_MAC)
                    || pending(WIFI_PWR)
                    || pending(WIFI_BB)
                    || pending(BT_MAC)
                    || pending(BT_BB)
                {
                    c.radio += 1;
                } else {
                    c.other += 1;
                }
            });
        });
    }
}

pub fn scan() {
    update(|c| c.scans += 1);
}
pub fn delay() {
    update(|c| c.delays += 1);
}

pub fn frame(start: &mut u32) {
    update(|c| c.frames += 1);
    let now = super::millis();
    let elapsed = now.wrapping_sub(*start);
    if elapsed < 5000 {
        return;
    }
    let c = critical_section::with(|cs| COUNTS.borrow(cs).take());
    *start = now;
    esp_println::println!(
        "PWR t={} ms={} timer={} adc={} i2c={} spi={} gpio={} usb={} radio={} other={} scans={} frames={} delays={}",
        now,
        elapsed,
        c.timer,
        c.adc,
        c.gauge,
        c.spi,
        c.gpio,
        c.usb,
        c.radio,
        c.other,
        c.scans,
        c.frames,
        c.delays
    );
}
