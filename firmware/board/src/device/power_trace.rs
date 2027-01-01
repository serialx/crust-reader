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
    let marks = critical_section::with(|cs| SPANS.borrow(cs).get());
    esp_println::println!("PWR app_span={} render_span={}", marks[0].1, marks[1].1);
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

// Measure from each guest thread's first local down to its deepest
// sampled peripheral request. This is a lower bound, not a watermark.
static SPANS: Mutex<Cell<[(usize, usize); 2]>> = Mutex::new(Cell::new([(0, 0); 2]));

pub fn start(index: usize, entry: &u8) {
    critical_section::with(|cs| {
        let cell = SPANS.borrow(cs);
        let mut marks = cell.get();
        marks[index].0 = core::ptr::from_ref(entry).addr();
        cell.set(marks);
    });
}

pub fn request(local: &u32) {
    let here = core::ptr::from_ref(local).addr();
    critical_section::with(|cs| {
        let cell = SPANS.borrow(cs);
        let mut marks = cell.get();
        for ((top, span), limit) in marks.iter_mut().zip([16384, 12288]) {
            let used = top.wrapping_sub(here);
            if used < limit {
                *span = (*span).max(used);
            }
        }
        cell.set(marks);
    });
}
