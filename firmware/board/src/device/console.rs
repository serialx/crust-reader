//! USB receives in IRQ-driven packets. Backpressure preserves complete
//! commands for the next application frame. esp-println owns all output.
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};
use esp_hal::{self as hal, Async, usb::usb_serial_jtag::UsbSerialJtag};

static RX: Channel<CriticalSectionRawMutex, u8, 192> = Channel::new();

static STOP: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static STOPPED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

pub async fn shutdown() {
    STOP.signal(());
    STOPPED.wait().await;
}
#[cfg(not(feature = "drive"))]
#[embassy_executor::task]
pub async fn receive(port: UsbSerialJtag<'static, Async>) {
    // Cancelling either pending read or queue backpressure releases both
    // halves and their wake locks before the hardware task isolates pads.
    embassy_futures::select::select(STOP.wait(), packets(port)).await;
    STOPPED.signal(());
}

async fn packets(mut port: UsbSerialJtag<'_, hal::Async>) {
    let mut bytes = [0u8; 64];
    loop {
        match port.read_async(&mut bytes).await {
            Ok(n) if n != 0 => {
                for &byte in &bytes[..n] {
                    RX.send(byte).await;
                }
            }
            _ => embassy_time::Timer::after_millis(10).await,
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn board_available() -> u32 {
    RX.len() as u32
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn board_read() -> i32 {
    RX.try_receive().map_or(-1, i32::from)
}

#[cfg(not(feature = "device_control"))]
#[unsafe(no_mangle)]
extern "C" fn board_screenshot_requested() -> bool {
    use core::cell::RefCell;
    use critical_section::Mutex;
    use crust_drivers::console::ScreenshotLine;
    use embassy_sync::once_lock::OnceLock;
    static LINE: OnceLock<Mutex<RefCell<ScreenshotLine>>> = OnceLock::new();
    let line = LINE.get_or_init(|| Mutex::new(RefCell::new(ScreenshotLine::default())));
    while let Ok(byte) = RX.try_receive() {
        if critical_section::with(|cs| line.borrow(cs).borrow_mut().push(byte)) {
            return true;
        }
    }
    false
}

// The USB owner lends the JTAG channel only while OTG is disconnected.
#[cfg(feature = "drive")]
pub async fn until_stopped(port: UsbSerialJtag<'_, Async>) {
    embassy_futures::select::select(STOP.wait(), packets(port)).await;
    STOPPED.signal(());
}
