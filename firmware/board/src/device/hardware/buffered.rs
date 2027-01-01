//! Buffered panels use a per-board SPI clock, optional reset and BUSY plan.
//! Keep the synchronous guest and its card borrow on the common request path.
use crate::device::{services::updates, sync};
mod preview;
use core::{cell::Cell, ffi::CStr};
use critical_section::Mutex as Critical;
use crust_drivers::{
    card::Card,
    keys::{Frame, Inbox, Keys},
    sd,
    sensors::Calendar,
};
#[cfg(not(feature = "sdmmc"))]
use embassy_embedded_hal::shared_bus::asynch::spi::SpiDevice;
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, mutex::Mutex,
    once_lock::OnceLock,
};
use embassy_time::{Delay, Duration, Timer, with_timeout};
use esp_hal::{
    Async,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    peripherals::{LPWR, Peripherals, TIMG0},
    spi::master::{Config, Spi},
    time::Rate,
    usb::usb_serial_jtag::UsbSerialJtag,
};
#[cfg(any(feature = "onepage", feature = "picco", feature = "eego_a4"))]
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    peripherals::ADC1,
};
use esp_radio_rtos_driver::semaphore::{SemaphoreHandle as Sem, SemaphoreKind};
#[cfg(feature = "drive")]
pub use preview::drive_active;
pub use preview::{prepare, serve};

pub(super) struct Panel {
    pub(super) cs: Output<'static>,
    pub(super) dc: Output<'static>,
    reset: Option<Output<'static>>,
    pub(super) busy: Input<'static>,
}

include!(concat!(env!("OUT_DIR"), "/requests.rs"));

#[unsafe(no_mangle)]
unsafe extern "C" fn board_panel(op: u32, ptr: usize, len: usize, arg: u32) -> u32 {
    let gate = GATE.try_get().unwrap();
    if op == 0 {
        assert!(gate.owner.take(None));
    }
    let value = call(
        op + 40,
        (arg >> 31) as usize,
        ptr,
        len,
        u64::from(arg & 0x7fff_ffff),
    );
    if op == 1 {
        gate.owner.give();
    }
    value as u32
}

fn sd_config() -> Config {
    Config::default().with_frequency(Rate::from_mhz(20))
}

impl Panel {
    async fn operation(&mut self, r: Request, bus: &mut Spi<'static, Async>) -> u64 {
        use embedded_hal_async::spi::SpiBus;
        match r.op {
            40 => {
                let clock = Rate::from_hz(preview::PANEL_HZ);
                if bus
                    .apply_config(&Config::default().with_frequency(clock))
                    .is_err()
                {
                    return 0;
                }
                self.cs.set_low();
            }
            41 => {
                self.cs.set_high();
                if bus.apply_config(&sd_config()).is_err() {
                    return 0;
                }
            }
            42..=44 => {
                self.dc
                    .set_level(if r.op == 42 { Level::Low } else { Level::High });
                if r.op == 44 {
                    let first = (r.arg & 255) as usize;
                    let end = first + ((r.arg >> 8) & 255) as usize;
                    if first >= end || end > 99 || !r.len.is_multiple_of(99) {
                        return 0;
                    }
                    for row in r.input().rchunks_exact(99) {
                        if SpiBus::write(bus, &row[first..end]).await.is_err() {
                            return 0;
                        }
                    }
                } else if SpiBus::write(bus, r.input()).await.is_err() {
                    return 0;
                }
                if SpiBus::flush(bus).await.is_err() {
                    return 0;
                }
            }
            45 => {
                if let Some(reset) = &mut self.reset {
                    reset.set_level(if r.arg == 0 { Level::Low } else { Level::High });
                }
            }
            46 => return self.busy.is_high() as u64,
            47 | 48 => {
                let plan = crust_drivers::panel::ready::Plan::new(
                    r.op == 48,
                    r.arg as u8,
                    (r.arg >> 8) as u8,
                );
                let wait = async {
                    if plan.settle > 0 {
                        Timer::after_millis(u64::from(plan.settle)).await;
                    }
                    if plan.assertion > 0 {
                        let working = async {
                            if plan.active_high {
                                self.busy.wait_for_high().await;
                            } else {
                                self.busy.wait_for_low().await;
                            }
                        };
                        if with_timeout(Duration::from_millis(u64::from(plan.assertion)), working)
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    if plan.active_high {
                        self.busy.wait_for_low().await;
                    } else {
                        self.busy.wait_for_high().await;
                    }
                };
                return with_timeout(Duration::from_millis(u64::from(plan.timeout)), wait)
                    .await
                    .is_ok() as u64;
            }
            49 => Timer::after_micros(r.arg).await,
            _ => return 0,
        }
        1
    }
}
