//! Fixed S3 wiring. Shared functions (GPIO0 and GPIO4) have one owner.
use super::*;
use esp_hal::{
    gpio::AnyPin,
    i2c::master::{Config as I2cConfig, I2c},
};

type Wire = I2c<'static, Async>;
type Rail = Option<Output<'static>>;

pub(super) struct Devices {
    buttons: [Option<Input<'static>>; 7],
    charge: Option<Input<'static>>,
    _charge_enable: Rail,
    _hold: [Rail; 2],
    display: Rail,
    card: Rail,
    touch: Rail,
    mic: Rail,
    bus: Wire,
    #[cfg(feature = "sticky")]
    digitizer: Wire,
}

fn key(pin: Option<AnyPin<'static>>) -> Option<Input<'static>> {
    pin.map(up)
}

fn rail(pin: Option<AnyPin<'static>>, high: bool) -> Rail {
    pin.map(|pin| {
        let mut output = drive(pin, high);
        output.set_pad_hold(false);
        output
    })
}

fn hold(rail: &mut Rail, high: bool) {
    if let Some(pin) = rail {
        pin.set_level(Level::from(high));
        pin.set_pad_hold(true);
    }
}

pub(super) fn connect(p: Peripherals) -> (Board, TIMG0<'static>) {
    let latch = [
        rail(optional_pin!(p, "power.latch0"), true),
        rail(optional_pin!(p, "power.latch1"), true),
    ];
    heap::psram(p.PSRAM);
    updates::bind(esp_hal::flash::Flash::new(p.FLASH, Default::default()).unwrap());
    crust_board::c3::RADIO.get_or_init(|| crust_board::c3::RadioPorts::new(p.WIFI, p.BT));
    #[cfg(feature = "sticky")]
    let master = p.I2C1;
    #[cfg(not(feature = "sticky"))]
    let master = p.I2C0;
    let bus = I2c::new(
        master,
        I2cConfig::default().with_frequency(Rate::from_hz(fact!("sensors.i2cHz"))),
    )
    .unwrap()
    .with_sda(pin!(p, "sensors.i2cSda"))
    .with_scl(pin!(p, "sensors.i2cScl"))
    .into_async();
    #[cfg(feature = "sticky")]
    let digitizer = I2c::new(
        p.I2C0,
        I2cConfig::default().with_frequency(Rate::from_khz(400)),
    )
    .unwrap()
    .with_sda(pin!(p, "touch.sda"))
    .with_scl(pin!(p, "touch.scl"))
    .into_async();
    let power = optional_pin!(p, "input.power").map(|pin: AnyPin<'static>| {
        let pull = if fact!("input.powerActiveHigh") != 0 {
            Pull::Down
        } else {
            Pull::Up
        };
        Input::new(pin, InputConfig::default().with_pull(pull))
    });
    #[cfg(feature = "ws397")]
    let back = None;
    #[cfg(not(feature = "ws397"))]
    let back = key(optional_pin!(p, "input.back"));
    #[cfg(feature = "sticky")]
    let confirm = None;
    #[cfg(not(feature = "sticky"))]
    let confirm = key(optional_pin!(p, "input.confirm"));
    let devices = Devices {
        buttons: [
            back,
            confirm,
            key(optional_pin!(p, "input.left")),
            key(optional_pin!(p, "input.right")),
            key(optional_pin!(p, "input.up")),
            key(optional_pin!(p, "input.down")),
            power,
        ],
        charge: key(optional_pin!(p, "batteryChargeStatus")),
        _hold: latch,
        _charge_enable: rail(
            optional_pin!(p, "power.chargeEnable"),
            fact!("power.chargeEnableActiveHigh") != 0,
        ),
        display: rail(optional_pin!(p, "display.powerEnable"), true),
        card: rail(
            optional_pin!(p, "sd.powerEnable"),
            fact!("sd.powerActiveHigh") != 0,
        ),
        touch: rail(
            optional_pin!(p, "touch.powerEnable"),
            fact!("touch.powerEnableActiveHigh") != 0,
        ),
        mic: rail(
            optional_pin!(p, "mic.enable"),
            fact!("mic.enableActiveHigh") == 0,
        ),
        bus,
        #[cfg(feature = "sticky")]
        digitizer,
    };
    let panel = Panel {
        cs: drive(pin!(p, "display.cs"), true),
        dc: drive(pin!(p, "display.dc"), true),
        reset: rail(optional_pin!(p, "display.rst"), true),
        busy: Input::new(pin!(p, "display.busy"), Default::default()),
    };
    let spi = Spi::new(
        p.SPI2,
        Config::default().with_frequency(Rate::from_hz(PANEL_HZ)),
    )
    .unwrap()
    .with_sck(pin!(p, "display.sclk"))
    .with_mosi(pin!(p, "display.mosi"));
    #[cfg(feature = "sticky")]
    let spi = spi.with_miso(pin!(p, "sd.miso"));
    #[cfg(feature = "eego_a4")]
    let card_spi = Spi::new(
        p.SPI3,
        Config::default().with_frequency(Rate::from_khz(400)),
    )
    .unwrap()
    .with_sck(pin!(p, "sd.sclk"))
    .with_mosi(pin!(p, "sd.mosi"))
    .with_miso(pin!(p, "sd.miso"))
    .into_async();
    #[cfg(feature = "sdmmc")]
    let native = native::Native {
        host: esp_hal::sdmmc::SdHostController::new(p.SDHOST, Default::default()).unwrap(),
        wires: [
            optional_pin!(p, "sdmmc.clk"),
            optional_pin!(p, "sdmmc.cmd"),
            optional_pin!(p, "sdmmc.d0"),
            optional_pin!(p, "sdmmc.d1"),
            optional_pin!(p, "sdmmc.d2"),
            optional_pin!(p, "sdmmc.d3"),
        ],
        #[cfg(feature = "metalio_eink4")]
        _dat3: up(p.GPIO46),
    };
    (
        Board {
            watchdog: p.TIMG1,
            lpwr: p.LPWR,
            devices,
            panel,
            spi: spi.into_async(),
            #[cfg(feature = "sdmmc")]
            native,
            #[cfg(not(feature = "sdmmc"))]
            sd_cs: drive(pin!(p, "sd.cs"), true),
            #[cfg(feature = "eego_a4")]
            card_spi,
            #[cfg(feature = "drive")]
            usb: usb::Ports {
                serial: p.USB_DEVICE,
                otg: p.USB_FS,
                dp: p.GPIO20,
                dm: p.GPIO19,
            },
            #[cfg(not(feature = "drive"))]
            usb: UsbSerialJtag::new(p.USB_DEVICE, p.GPIO20, p.GPIO19, Default::default())
                .unwrap()
                .into_async(),
        },
        p.TIMG0,
    )
}

impl Devices {
    pub async fn begin(&mut self) {
        #[cfg(feature = "sticky")]
        Timer::after_millis(80).await;
    }
    #[cfg(feature = "sdmmc")]
    pub async fn prepare_card(&mut self) {
        if let Some(power) = &mut self.card
            && fact!("sd.powerCycleOnMount") != 0
        {
            power.set_high();
            Timer::after_millis(80).await;
            power.set_low();
            Timer::after_millis(120).await;
        }
    }
    pub async fn sample(&mut self) -> u8 {
        let mut down = 0;
        for (i, button) in self.buttons.iter().enumerate() {
            let high = i == 6 && fact!("input.powerActiveHigh") != 0;
            if button.as_ref().is_some_and(|pin| pin.is_high() == high) {
                down |= 1 << i;
            }
        }
        down
    }
    pub async fn battery(&mut self) -> Option<u16> {
        let mut data = [0; 2];
        let (register, len) = match fact!("batteryGauge.gaugeType") {
            0 => (0x2c, 2),
            2 => (0xa4, 1),
            _ => (0x04, 1),
        };
        self.bus
            .write_read_async(
                (fact!("batteryGauge.gaugeAddr") as i16) as u8,
                &[register],
                &mut data[..len],
            )
            .await
            .ok()?;
        let percent = u16::from_le_bytes(data);
        (percent <= 100).then_some(percent)
    }
    pub async fn usb(&mut self) -> bool {
        self.charge
            .as_ref()
            .is_some_and(|pin| pin.is_high() == (fact!("batteryChargeStatusActiveHigh") != 0))
    }
    pub async fn park(&mut self, panel: &mut Panel) {
        hold(
            &mut panel.reset,
            self.display.is_none() && !cfg!(any(feature = "ws397", feature = "picco")),
        );
        hold(&mut self.display, false);
        hold(&mut self.card, fact!("sd.powerActiveHigh") == 0);
        hold(&mut self.touch, fact!("touch.powerEnableActiveHigh") == 0);
        hold(&mut self.mic, fact!("mic.enableActiveHigh") == 0);
        if let Some(pin) = &mut self.buttons[6] {
            wake(pin, fact!("input.powerActiveHigh") != 0).await;
        } else {
            // PaperMono keeps Up as an RTC-capable wake input.
            wake(self.buttons[4].as_mut().unwrap(), false).await;
        }
    }
}
