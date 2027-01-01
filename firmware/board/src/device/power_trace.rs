//! Observe idle while running the scheduler's normal unmasked wait.
//! The idle context can be discarded when an interrupt switches tasks.
//! Count its first interrupt at dispatch, without changing the mask.
use core::cell::Cell;
use critical_section::Mutex;
use esp_hal::{
    interrupt::{CpuInterrupt, InterruptStatus, wait_for_interrupt},
    peripherals::Interrupt::*,
};
use portable_atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Default)]
struct Counts {
    timer: u32,
    adc: u32,
    gauge: u32,
    spi: u32,
    gpio: u32,
    usb: u32,
    radio: u32,
    software: u32,
    other: u32,
    noirq: u32,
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
        software: 0,
        other: 0,
        noirq: 0,
        scans: 0,
        frames: 0,
        delays: 0,
    };
}

#[inline(always)]
fn update(f: impl FnOnce(&mut Counts)) {
    critical_section::with(|cs| {
        let cell = COUNTS.borrow(cs);
        let mut value = cell.get();
        f(&mut value);
        cell.set(value);
    });
}

static WAITING: AtomicBool = AtomicBool::new(false);

pub extern "C" fn idle() -> ! {
    loop {
        WAITING.store(true, Ordering::Relaxed);
        wait_for_interrupt();
        critical_section::with(|_| {
            if WAITING.load(Ordering::Relaxed) {
                WAITING.store(false, Ordering::Relaxed);
                update(|c| c.noirq += 1);
            }
        });
    }
}

// Only the power-trace image wraps esp-hal 1.3.0's handle_interrupts.
// Keep the dispatch path in instruction RAM, including during flash work.
unsafe extern "Rust" {
    fn __real_handle_interrupts(interrupt: CpuInterrupt);
}

#[unsafe(no_mangle)]
#[esp_hal::ram]
unsafe fn __wrap_handle_interrupts(interrupt: CpuInterrupt) {
    // The only core has not yet enabled interrupt nesting.
    if WAITING.load(Ordering::Relaxed) {
        WAITING.store(false, Ordering::Relaxed);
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
            } else if pending(FROM_CPU_INTR0)
                || pending(FROM_CPU_INTR1)
                || pending(FROM_CPU_INTR2)
                || pending(FROM_CPU_INTR3)
            {
                c.software += 1;
            } else {
                c.other += 1;
            }
        });
    }
    // SAFETY: forward the exact CPU interrupt once with the original ABI,
    // on the original trap stack and before any pending flag is cleared.
    unsafe { __real_handle_interrupts(interrupt) };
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
        "PWR t={} ms={} timer={} adc={} i2c={} spi={} gpio={} usb={} radio={} sw={} other={} noirq={} debug={} scans={} frames={} delays={}",
        now,
        elapsed,
        c.timer,
        c.adc,
        c.gauge,
        c.spi,
        c.gpio,
        c.usb,
        c.radio,
        c.software,
        c.other,
        c.noirq,
        u8::from(esp_hal::debugger::debugger_connected()),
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
