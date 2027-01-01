//! Only the hardware task can cut the rail or arm the wake contact.
use crust_drivers::{
    keys::{Frame, Keys, Sample},
    power::{Boot, Check, Verify, Wake},
    sensors::Sensors,
};
use embassy_time::Timer;
use esp_hal::{
    Async,
    analog::adc::{Adc, AdcCalCurve, AdcPin},
    gpio::Input,
    i2c::master::I2c,
    peripherals::{ADC1, GPIO0, GPIO1, GPIO2},
    rtc_cntl::{SocResetReason, WakeupSource},
};

type Analog = ADC1<'static>;
pub struct Contacts {
    pub adc: Adc<'static, Analog, Async>,
    pub front: AdcPin<GPIO1<'static>, Analog>,
    pub side: AdcPin<GPIO2<'static>, Analog>,
    pub button: Input<'static>,
}

pub enum Battery {
    Gauge(Sensors<I2c<'static, Async>>),
    Divider {
        usb: Input<'static>,
        pin: Option<AdcPin<GPIO0<'static>, Analog, AdcCalCurve<Analog>>>,
    },
}

impl Battery {
    pub async fn percent(&mut self, adc: &mut Adc<'static, Analog, Async>) -> Option<u16> {
        match self {
            Self::Gauge(gauge) => gauge.percent().await,
            Self::Divider { pin, .. } => {
                let mv = match pin {
                    Some(pin) => adc.read_oneshot(pin).await.ok(),
                    None => None,
                };
                Some(crust_drivers::power::divider_percent(mv))
            }
        }
    }

    pub async fn usb(&mut self) -> bool {
        match self {
            Self::Gauge(gauge) => gauge.charging().await,
            Self::Divider { usb, .. } => usb.is_high(),
        }
    }
}

unsafe extern "C" {
    fn xp_hal_wake_reason(
        deep: bool,
        button: bool,
        undefined: bool,
        power: bool,
        unknown: bool,
        usb: bool,
        cold_button: bool,
    ) -> u32;
}

// The charging fixture changes the cable input for this decision only.
#[cfg_attr(feature = "ui_oracle", inline(never))]
fn reason(usb: bool) -> Wake {
    let reset = esp_hal::system::reset_reason();
    let source = esp_hal::rtc_cntl::wakeup_cause();
    // SAFETY: the shared HAL takes only boolean values and borrows no memory.
    let code = unsafe {
        xp_hal_wake_reason(
            reset == Some(SocResetReason::CoreDeepSleep),
            source.contains(WakeupSource::Gpio),
            source.iter().next().is_none(),
            reset == Some(SocResetReason::ChipPowerOn),
            reset.is_none(),
            usb,
            true,
        )
    };
    match code {
        0 => Wake::Power,
        1 => Wake::Flash,
        2 => Wake::Usb,
        _ => Wake::Other,
    }
}

impl Contacts {
    pub async fn sample(&mut self) -> Sample {
        Sample {
            first: self.adc.read_oneshot(&mut self.front).await.unwrap_or(4095),
            second: self.adc.read_oneshot(&mut self.side).await.unwrap_or(4095),
            power: self.button.is_low(),
        }
    }

    pub async fn boot(&mut self, keys: &mut Keys, usb: bool) -> Boot {
        let cause = reason(usb);
        if cause != Wake::Power {
            return Boot {
                cause,
                verified: false,
                keys: Frame::default(),
            };
        }
        let mut verify = Verify::new(super::millis(), self.button.is_low());
        let mut check = verify.sample(keys, self.sample().await, super::millis());
        loop {
            check = match check {
                Check::SampleAgain => {
                    Timer::after_millis(1).await;
                    verify.sample(keys, self.sample().await, super::millis())
                }
                Check::WaitForHold => {
                    Timer::after_millis(5).await;
                    verify.contact(self.button.is_low(), super::millis())
                }
                Check::Done(held) => return verify.finish(held),
            };
        }
    }
}

#[cfg(not(feature = "device_control"))]
use esp_hal::{
    gpio::{Event, Output, WakeupConfig},
    peripherals::LPWR,
    rtc_cntl::sleep::{LowPower, RtcSleepConfig},
};

#[cfg(not(feature = "device_control"))]
pub async fn park(
    lpwr: LPWR<'static>,
    rail: &mut Output<'static>,
    reset: &mut Output<'static>,
    power: &mut Input<'static>,
) -> ! {
    // X3 SD enable and X4 battery latch share the pin. Both keep the
    // panel powered and RESET high. The pin drivers release holds at boot.
    rail.set_low();
    rail.set_pad_hold(true);
    reset.set_high();
    reset.set_pad_hold(true);
    while power.is_low() {
        Timer::after_millis(50).await;
    }
    power
        .apply_wakeup_config(&WakeupConfig::default().with_low_power_path(true))
        .unwrap();
    power.listen(Event::LowLevel);
    LowPower::new(lpwr).sleep_deep(RtcSleepConfig::deep())
}
