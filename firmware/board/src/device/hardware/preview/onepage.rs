//! BoardConfig.h:2071-2113. RESET doubles as SD enable. Never configure
//! a second driver for GPIO27, including on wake.
use super::*;
use esp_hal::{
    analog::adc::{AdcCalCurve, AdcPin},
    peripherals::{GPIO4, GPIO5},
};
type Analog = ADC1<'static>;
type Channel<P> = AdcPin<P, Analog, AdcCalCurve<Analog>>;

pub(super) struct Devices {
    adc: Adc<'static, Analog, Async>,
    keys: Option<Channel<GPIO4<'static>>>,
    cell: Option<Channel<GPIO5<'static>>>,
    power: Input<'static>,
    previous: Input<'static>,
    next: Input<'static>,
    usb: Input<'static>,
    charge: Output<'static>,
}

pub(super) fn connect(p: Peripherals) -> (Board, TIMG0<'static>) {
    heap::psram(p.PSRAM);
    updates::bind(esp_hal::flash::Flash::new(p.FLASH, Default::default()).unwrap());
    crust_board::c3::RADIO.get_or_init(|| crust_board::c3::RadioPorts::new(p.WIFI, p.BT));
    let reset = drive(pin!(p, "display.rst"), true);
    let mut adc = AdcConfig::new();
    let keys = adc
        .enable_pin_with_cal(pin!(p, "input.adcLadderPin"), Attenuation::_11dB)
        .ok();
    let cell = adc
        .enable_pin_with_cal(pin!(p, "batteryAdc"), Attenuation::_11dB)
        .ok();
    let devices = Devices {
        adc: Adc::new(p.ADC1, adc).unwrap().into_async(),
        keys,
        cell,
        power: up(pin!(p, "input.power")),
        previous: up(pin!(p, "input.up")),
        next: up(pin!(p, "input.down")),
        usb: up(pin!(p, "usbDetect")),
        charge: drive(pin!(p, "power.chargeEnable"), true),
    };
    let panel = Panel {
        cs: drive(pin!(p, "display.cs"), true),
        dc: drive(pin!(p, "display.dc"), true),
        reset: Some(reset),
        busy: Input::new(pin!(p, "display.busy"), Default::default()),
    };
    let spi = Spi::new(
        p.SPI2,
        Config::default().with_frequency(Rate::from_khz(400)),
    )
    .unwrap()
    .with_sck(pin!(p, "sd.sclk"))
    .with_miso(pin!(p, "sd.miso"))
    .with_mosi(pin!(p, "sd.mosi"))
    .into_async();
    (
        Board {
            watchdog: p.TIMG1,
            lpwr: p.LPWR,
            devices,
            panel,
            spi,
            sd_cs: drive(pin!(p, "sd.cs"), true),
            usb: UsbSerialJtag::new(p.USB_DEVICE, p.GPIO13, p.GPIO12, Default::default())
                .unwrap()
                .into_async(),
        },
        p.TIMG0,
    )
}

impl Devices {
    pub async fn begin(&mut self) {
        // SDCardManager.cpp:217-227
        Timer::after_millis(80).await;
    }
    pub async fn sample(&mut self) -> u8 {
        let mv = match &mut self.keys {
            Some(pin) => self.adc.read_oneshot(pin).await.ok(),
            None => None,
        };
        crust_drivers::keys::onepage(mv)
            | u8::from(self.previous.is_low()) << 4
            | u8::from(self.next.is_low()) << 5
            | u8::from(self.power.is_low()) << 6
    }
    pub async fn battery(&mut self) -> Option<u16> {
        // BatteryMonitor.cpp:993-1009. Resume charging even on ADC failure.
        let pin = self.cell.as_mut()?;
        self.charge.set_low();
        Timer::after_millis(5).await;
        let sample = self.adc.read_oneshot(pin).await;
        self.charge.set_high();
        Some(crust_drivers::power::divider_percent(sample.ok()))
    }
    pub async fn usb(&mut self) -> bool {
        self.usb.is_low()
    }
    pub async fn park(&mut self, panel: &mut Panel) {
        if let Some(reset) = &mut panel.reset {
            reset.set_low();
            reset.set_pad_hold(true);
        }
        wake(&mut self.power, false).await;
    }
}
