//! Fixed S3 wiring. Shared functions (GPIO0 and GPIO4) have one owner.
use super::*;
#[cfg(any(
    feature = "x4pro",
    feature = "x4c",
    feature = "sticky",
    feature = "picco"
))]
mod probe;
use crust_drivers::peripherals::touch::{self, Controller, Geometry, Gesture};
use esp_hal::gpio::Flex;
#[cfg(any(feature = "x4pro", feature = "metalio_eink4"))]
mod pwm;
#[cfg(any(feature = "x4pro", feature = "picco", feature = "eego_a4"))]
include!(concat!(env!("CRUST_NATIVE"), "/light.rs"));
#[cfg(any(
    feature = "x4pro",
    feature = "picco",
    feature = "eego_a4",
    feature = "papermono"
))]
use crust_drivers::peripherals::light;
use crust_drivers::peripherals::supply;
#[cfg(any(feature = "eego_a4", feature = "picco"))]
use esp_hal::analog::adc::{AdcCalCurve, AdcPin};
#[cfg(feature = "picco")]
type Voltage = esp_hal::peripherals::GPIO1<'static>;
#[cfg(feature = "eego_a4")]
type Voltage = esp_hal::peripherals::GPIO10<'static>;
use crust_drivers::peripherals::{Bus as Registers, Chip, Clock, Motion};
#[cfg(feature = "papermono")]
const BMI: &[u8] = include_bytes!(concat!(env!("CRUST_NATIVE"), "/bmi.bin"));
#[cfg(not(feature = "papermono"))]
const BMI: &[u8] = &[];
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
    hold: [Rail; 2],
    display: Rail,
    card: Rail,
    touch: Rail,
    mic: Rail,
    bus: Wire,
    kind: Option<Controller>,
    touch_address: u8,
    reset: Rail,
    irq: Option<Flex<'static>>,
    toggle: Option<Input<'static>>,
    gesture: Gesture,
    virtual_keys: u8,
    #[cfg(feature = "papermono")]
    button_poll: u32,
    #[cfg(feature = "papermono")]
    pulse: u32,
    #[cfg(feature = "x4pro")]
    lamp: pwm::Pwm,
    #[cfg(feature = "metalio_eink4")]
    pub motor: pwm::Motor,
    #[cfg(feature = "eego_a4")]
    enable: Output<'static>,
    #[cfg(any(feature = "eego_a4", feature = "picco"))]
    lit: bool,
    #[cfg(any(feature = "eego_a4", feature = "picco"))]
    cell: Option<AdcPin<Voltage, ADC1<'static>, AdcCalCurve<ADC1<'static>>>>,
    #[cfg(any(feature = "eego_a4", feature = "picco"))]
    adc: Adc<'static, ADC1<'static>, Async>,
    #[cfg(feature = "picco")]
    charger: Option<u8>,
    #[cfg(feature = "picco")]
    wake_held: bool,
    #[cfg(feature = "papermono")]
    ioe: Option<u8>,
    #[cfg(any(feature = "sticky", feature = "metalio_eink4"))]
    capacity: crust_drivers::capacity::Capacity,
    #[cfg(any(feature = "x4pro", feature = "x4c"))]
    calibrated: bool,
    clock: Option<Clock>,
    motion: Option<Motion>,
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
    #[cfg(any(feature = "picco", feature = "eego_a4"))]
    let mut adc = AdcConfig::new();
    let devices = Devices {
        kind: None,
        touch_address: 0,
        reset: rail(optional_pin!(p, "touch.reset"), true),
        irq: optional_pin!(p, "touch.irq").map(|pin: AnyPin<'static>| {
            let mut line = Flex::new(pin);
            line.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
            line.set_input_enable(true);
            line
        }),
        toggle: key(optional_pin!(p, "input.toggleSwitch")),
        gesture: Gesture::default(),
        virtual_keys: 0,
        #[cfg(feature = "papermono")]
        button_poll: 0,
        #[cfg(feature = "papermono")]
        pulse: 0,
        #[cfg(feature = "x4pro")]
        lamp: pwm::Pwm::new(
            p.LEDC,
            pin!(p, "frontlight.gpio").into(),
            optional_pin!(p, "frontlight.gpioWarm"),
            fact!("frontlight.pwmFrequency"),
        ),
        #[cfg(feature = "metalio_eink4")]
        motor: pwm::Motor {
            pwm: pwm::Pwm::new(
                p.LEDC,
                pin!(p, "haptic.gpio").into(),
                None,
                fact!("haptic.pwmFrequency"),
            ),
            gain: 255,
            enabled: false,
            sequence: None,
        },
        #[cfg(feature = "eego_a4")]
        enable: drive(pin!(p, "i2cFrontlight.enable"), false),
        #[cfg(any(feature = "eego_a4", feature = "picco"))]
        lit: false,
        #[cfg(any(feature = "picco", feature = "eego_a4"))]
        cell: adc
            .enable_pin_with_cal(pin!(p, "batteryAdc"), Attenuation::_11dB)
            .ok(),
        #[cfg(any(feature = "picco", feature = "eego_a4"))]
        adc: Adc::new(p.ADC1, adc).unwrap().into_async(),
        #[cfg(feature = "picco")]
        charger: None,
        #[cfg(feature = "picco")]
        wake_held: false,
        #[cfg(feature = "papermono")]
        ioe: None,
        #[cfg(any(feature = "sticky", feature = "metalio_eink4"))]
        capacity: Default::default(),
        #[cfg(any(feature = "x4pro", feature = "x4c"))]
        calibrated: false,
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
        hold: latch,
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
        clock: None,
        motion: None,
        #[cfg(feature = "sticky")]
        digitizer,
    };
    #[allow(unused_mut)]
    let mut panel = Panel {
        cs: drive(pin!(p, "display.cs"), true),
        dc: drive(pin!(p, "display.dc"), true),
        reset: rail(optional_pin!(p, "display.rst"), true),
        busy: Input::new(
            pin!(p, "display.busy"),
            InputConfig::default().with_pull(if cfg!(any(feature = "sticky", feature = "picco")) {
                Pull::Up
            } else {
                Pull::None
            }),
        ),
    };
    #[allow(unused_mut)]
    let mut clock = pin!(p, "display.sclk");
    #[allow(unused_mut)]
    let mut data = pin!(p, "display.mosi");
    #[cfg(any(
        feature = "x4pro",
        feature = "x4c",
        feature = "sticky",
        feature = "picco"
    ))]
    probe::identify(&mut panel, clock.reborrow().into(), data.reborrow().into());
    let spi = Spi::new(
        p.SPI2,
        Config::default().with_frequency(Rate::from_hz(PANEL_HZ)),
    )
    .unwrap()
    .with_sck(clock);
    #[cfg(any(feature = "x4pro", feature = "x4c", feature = "eego_a4"))]
    let spi = spi.with_sio0(data);
    #[cfg(not(any(feature = "x4pro", feature = "x4c", feature = "eego_a4")))]
    let spi = spi.with_mosi(data);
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

#[cfg(feature = "eego_a4")]
#[unsafe(no_mangle)]
extern "C" fn board_eego_uid() -> u32 {
    light::eego_uid(crust_flash::c3::station_address())
}

impl Devices {
    async fn start_touch(&mut self) -> Option<Controller> {
        let kind = Controller::select(fact!("touch.controller"))?;
        let addr = (fact!("touch.i2cAddress") as i16) as u8;
        self.touch_address = addr;
        #[cfg(feature = "sticky")]
        let b = &mut Registers(&mut self.digitizer);
        #[cfg(not(feature = "sticky"))]
        let b = &mut Registers(&mut self.bus);
        match kind {
            Controller::Gt911 => {
                Timer::after_millis(50).await;
                let irq = self.irq.as_mut()?;
                let rst = self.reset.as_mut()?;
                for high in [false, true] {
                    irq.set_output_enable(true);
                    rst.set_low();
                    irq.set_level(Level::from(high));
                    Timer::after_millis(10).await;
                    rst.set_high();
                    Timer::after_millis(10).await;
                    irq.set_level(Level::from(high));
                    Timer::after_millis(50).await;
                    irq.set_output_enable(false);
                    Timer::after_millis(50).await;
                    for candidate in [addr, (fact!("touch.i2cAddressAlt") as i16) as u8] {
                        if candidate != 0 && b.write(candidate, &[]).await.is_some() {
                            self.touch_address = candidate;
                            return Some(kind);
                        }
                    }
                }
                return None;
            }
            Controller::Ft5x06 => {
                #[cfg(feature = "papermono")]
                {
                    let ioe = self.ioe?;
                    b.expander(ioe, 5, 4096, true).await?;
                    b.expander(ioe, 5, 32, false).await?;
                    b.expander(ioe, 3, 4128, true).await?;
                    Timer::after_millis(8).await;
                    b.expander(ioe, 5, 32, true).await?;
                    Timer::after_millis(120).await;
                }
                for _ in 0..16 {
                    if touch::ft_start(b, addr).await.is_some() {
                        return Some(kind);
                    }
                    Timer::after_millis(50).await;
                }
                return None;
            }
            Controller::Cst816 => {}
            Controller::Gslx680 => {
                #[cfg(feature = "eego_a4")]
                {
                    let rst = self.reset.as_mut()?;
                    rst.set_low();
                    Timer::after_millis(20).await;
                    rst.set_high();
                    Timer::after_millis(50).await;
                    touch::gsl_start(
                        b,
                        &mut Delay,
                        addr,
                        include_bytes!(concat!(env!("CRUST_NATIVE"), "/gsl.bin")),
                    )
                    .await?;
                }
            }
            Controller::Tma525 => {
                let rst = self.reset.as_mut()?;
                rst.set_high();
                Timer::after_millis(1).await;
                rst.set_low();
                Timer::after_millis(10).await;
                rst.set_high();
                Timer::after_millis(50).await;
                touch::tma_start(b, &mut Delay, self.irq.as_mut()?, addr, || {
                    super::super::super::millis()
                })
                .await?;
            }
        }
        Some(kind)
    }
    async fn contact(&mut self) {
        let Some(kind) = self.kind else {
            return;
        };
        #[cfg(feature = "sticky")]
        let b = &mut Registers(&mut self.digitizer);
        #[cfg(not(feature = "sticky"))]
        let b = &mut Registers(&mut self.bus);
        let g = Geometry {
            min: [fact!("touch.rawMinX"), fact!("touch.rawMinY")],
            max: [fact!("touch.rawMaxX"), fact!("touch.rawMaxY")],
            swap: fact!("touch.swapXY") != 0,
            flip: [fact!("touch.flipX") != 0, fact!("touch.flipY") != 0],
        };
        self.virtual_keys = self
            .gesture
            .scan(
                (kind, self.touch_address),
                b,
                &mut Delay,
                self.irq.as_mut(),
                &g,
                super::super::super::millis(),
            )
            .await;
    }
    pub fn read_touch(&mut self, r: &Request) -> u64 {
        if r.slot == 1 {
            self.gesture.suppress();
            return 1;
        }
        let mut event = self.gesture.take();
        if self.kind.is_some() {
            event.flags |= 1024;
        }
        if self.toggle.as_ref().is_some_and(|pin| pin.is_low()) {
            event.flags |= 2048;
        }
        // SAFETY: the guest loans one Events structure until this reply.
        unsafe {
            (r.ptr as *mut touch::Events).write(event);
        }
        1
    }
    pub async fn light(&mut self, _probe: bool, _level: u8, _warm: u8) -> bool {
        #[cfg(feature = "x4pro")]
        {
            _probe || self.lamp.set(light::pwm(_level, _warm, &GAMMA))
        }
        #[cfg(feature = "papermono")]
        {
            let b = &mut Registers(&mut self.bus);
            if _probe {
                light::paper_setup(b).await.is_some()
            } else {
                light::paper(b, _level).await.is_some()
            }
        }
        #[cfg(feature = "picco")]
        {
            if _probe {
                return true;
            }
            let codes = (_level > 0)
                .then(|| light::blend(&LUT, STEP[usize::from(_level.min(100) - 1)], _warm));
            let ok = light::picco(&mut Registers(&mut self.bus), &mut Delay, !self.lit, codes)
                .await
                .is_some();
            self.lit = ok && _level != 0;
            ok
        }
        #[cfg(feature = "eego_a4")]
        {
            let b = &mut Registers(&mut self.bus);
            if _probe {
                self.enable.set_high();
                Timer::after_millis(2).await;
                let present = b.write(fact!("i2cFrontlight.address"), &[]).await.is_some();
                self.enable.set_low();
                return present && light::eego_lit(board_eego_uid());
            }
            if _level != 0 {
                self.enable.set_high();
            }
            let ok = light::eego(b, &mut Delay, !self.lit, _level, _warm, &OFFSET)
                .await
                .is_some();
            self.lit = ok && _level != 0;
            if !self.lit {
                self.enable.set_low();
            }
            ok
        }
        #[cfg(not(any(
            feature = "x4pro",
            feature = "picco",
            feature = "eego_a4",
            feature = "papermono"
        )))]
        false
    }
    pub async fn set_calendar(&mut self, date: Calendar, weekday: u8) -> bool {
        let Some(clock) = self.clock else {
            return false;
        };
        clock
            .set(
                &mut Registers(&mut self.bus),
                fact!("sensors.rtcAddr"),
                date,
                weekday,
            )
            .await
            .is_some()
    }
    pub async fn calendar(&mut self) -> Option<Calendar> {
        self.clock?
            .now(&mut Registers(&mut self.bus), fact!("sensors.rtcAddr"))
            .await
    }
    pub async fn imu(&mut self, r: &Request) -> bool {
        let bus = &mut Registers(&mut self.bus);
        match r.slot {
            0 => {
                self.motion = Motion::begin(
                    bus,
                    &mut Delay,
                    fact!("sensors.imuType"),
                    fact!("sensors.imuAddr"),
                )
                .await;
                self.motion.is_some()
            }
            _ => {
                let Some(imu) = self.motion.as_mut() else {
                    return false;
                };
                match r.slot {
                    1 => imu.sleep(bus).await.is_some(),
                    2 => imu.wake(bus, &mut Delay).await.is_some(),
                    3 => imu.chip != Chip::Sc7a20,
                    4 => {
                        let axes = [
                            fact!("sensors.imuSwapXY") != 0,
                            fact!("sensors.imuFlipX") != 0,
                            fact!("sensors.imuFlipY") != 0,
                        ];
                        let Some(xy) = imu.tilt(bus, &mut Delay, BMI, axes).await else {
                            return false;
                        };
                        // SAFETY: board_imu lends two writable floats until the reply.
                        unsafe {
                            (r.ptr as *mut [f32; 2]).write(xy);
                        }
                        true
                    }
                    _ => false,
                }
            }
        }
    }
    #[cfg(any(feature = "sticky", feature = "metalio_eink4"))]
    pub async fn load_capacity(&mut self) -> bool {
        self.capacity
            .poll(
                &mut crust_drivers::sensors::Sensors(&mut self.bus),
                &mut Delay,
                super::super::super::millis(),
            )
            .await
    }
    pub async fn begin(&mut self) {
        #[cfg(feature = "papermono")]
        {
            self.ioe = supply::paper(&mut Registers(&mut self.bus), &mut Delay).await;
        }
        #[cfg(feature = "metalio_eink4")]
        supply::metalio(&mut Registers(&mut self.bus), &mut Delay).await;
        #[cfg(feature = "ws397")]
        supply::axp2101(&mut Registers(&mut self.bus), true).await;
        #[cfg(feature = "picco")]
        {
            self.charger = supply::charger(
                &mut Registers(&mut self.bus),
                fact!("batteryGauge.chargerAddr"),
            )
            .await;
        }
        #[cfg(feature = "eego_a4")]
        supply::cw2015(
            &mut Registers(&mut self.bus),
            &mut Delay,
            fact!("batteryGauge.gaugeAddr"),
            include_bytes!(concat!(env!("CRUST_NATIVE"), "/battery.bin")),
        )
        .await;
        self.kind = self.start_touch().await;
        if let Some(clock) = Clock::from_board(fact!("sensors.rtcType"))
            && clock
                .begin(
                    &mut Registers(&mut self.bus),
                    fact!("sensors.rtcAddr"),
                    &mut Delay,
                )
                .await
                .is_some()
        {
            self.clock = Some(clock);
        }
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
        #[cfg(feature = "metalio_eink4")]
        self.motor.update(super::super::super::millis());
        self.contact().await;
        let mut down = self.virtual_keys;
        #[cfg(feature = "papermono")]
        {
            let now = super::super::super::millis();
            if now.wrapping_sub(self.button_poll) >= 250 {
                self.button_poll = now;
                if Registers(&mut self.bus)
                    .byte(supply::PM, 0x48)
                    .await
                    .is_some_and(|v| v & 128 != 0)
                {
                    self.pulse = now;
                }
            }
            if self.pulse != 0 && now.wrapping_sub(self.pulse) < 35 {
                down |= 64;
            }
        }
        for (i, button) in self.buttons.iter().enumerate() {
            let high = i == 6 && fact!("input.powerActiveHigh") != 0;
            if button.as_ref().is_some_and(|pin| pin.is_high() == high) {
                down |= 1 << i;
            }
        }
        #[cfg(feature = "ws397")]
        if down & 64 != 0 {
            down |= 1;
        }
        #[cfg(feature = "metalio_eink4")]
        if let Some(raw) = Registers(&mut self.bus).read(32, 0).await {
            let pins = u16::from_le_bytes(raw);
            down |= u8::from(pins & 256 == 0) << 4 | u8::from(pins & 128 == 0) << 5;
        }
        down
    }
    pub async fn battery(&mut self) -> Option<u16> {
        let bus = &mut Registers(&mut self.bus);
        #[cfg(feature = "picco")]
        {
            let mut mv = [0; 3];
            for v in &mut mv {
                *v = self.adc.read_oneshot(self.cell.as_mut()?).await.ok()?;
            }
            let status = bus
                .byte(self.charger.unwrap_or(3), 8)
                .await
                .unwrap_or_default();
            Some(supply::picco(mv, status))
        }
        #[cfg(feature = "papermono")]
        {
            let v = bus.read::<8>(supply::PM, 0x20).await?;
            Some(crust_drivers::power::divider_percent(Some(
                u16::from_le_bytes([v[2], v[3]]) / 2,
            )))
        }
        #[cfg(not(any(feature = "papermono", feature = "picco")))]
        {
            let addr = fact!("batteryGauge.gaugeAddr");
            #[cfg(any(feature = "x4pro", feature = "x4c"))]
            if !self.calibrated {
                supply::cw2017(
                    bus,
                    &mut Delay,
                    addr,
                    include_bytes!(concat!(env!("CRUST_NATIVE"), "/battery.bin")),
                )
                .await?;
                self.calibrated = true;
            }
            let pct = supply::percentage(bus, addr, fact!("batteryGauge.gaugeType")).await;
            #[cfg(any(feature = "x4pro", feature = "x4c"))]
            {
                self.calibrated = pct.is_some();
            }
            #[cfg(feature = "eego_a4")]
            if pct.is_none() {
                let mv = self.adc.read_oneshot(self.cell.as_mut()?).await.ok()?;
                return Some(crust_drivers::power::divider_percent(Some(
                    (u32::from(mv) * 1559 / 2000) as u16,
                )));
            }
            pct
        }
    }
    // HalPowerManager.cpp:173-202. Between samples the task yields on
    // the physical Power edge or the same 30 second polling deadline.
    #[cfg(feature = "picco")]
    pub async fn charge_poll(&mut self, first: bool) -> u64 {
        let power = self.buttons[6].as_mut().unwrap();
        if first {
            while power.is_low() {
                Timer::after_millis(10).await;
                crate::device::protection::frame_completed();
            }
        } else {
            let _ = with_timeout(Duration::from_secs(30), power.wait_for_low()).await;
            if power.is_low() {
                self.wake_held = true;
                return 1;
            }
        }
        crate::device::protection::frame_completed();
        let Some(a) = self.charger else {
            return 0;
        };
        let status = Registers(&mut self.bus).byte(a, 8).await;
        u64::from(supply::charge_state(status))
    }
    pub async fn usb(&mut self) -> bool {
        #[cfg(feature = "ws397")]
        if let Some(v) = Registers(&mut self.bus).byte(0x34, 0).await {
            return v & 32 != 0;
        }
        #[cfg(feature = "papermono")]
        if let Some(v) = Registers(&mut self.bus).byte(supply::PM, 4).await {
            return v & 3 != 0;
        }
        #[cfg(feature = "picco")]
        if let Some(a) = self.charger
            && let Some(v) = Registers(&mut self.bus).byte(a, 8).await
        {
            return v & 2 != 0;
        }
        #[cfg(any(feature = "sticky", feature = "metalio_eink4"))]
        if let Some(v) = Registers(&mut self.bus)
            .read(fact!("batteryGauge.gaugeAddr"), 0xc)
            .await
        {
            return i16::from_le_bytes(v) > 0;
        }
        self.charge
            .as_ref()
            .is_some_and(|pin| pin.is_high() == (fact!("batteryChargeStatusActiveHigh") != 0))
    }
    #[cfg(feature = "papermono")]
    pub async fn panel_reset(&mut self, high: bool) -> Option<()> {
        Registers(&mut self.bus)
            .expander(self.ioe?, 5, 16, high)
            .await
    }
    pub async fn park(&mut self, panel: &mut Panel) {
        self.light(false, 0, 0).await;
        #[cfg(feature = "metalio_eink4")]
        self.motor.command(0, 0, 0);
        hold(
            &mut panel.reset,
            self.display.is_none() && !cfg!(any(feature = "ws397", feature = "picco")),
        );
        hold(&mut self.display, false);
        hold(&mut self.card, fact!("sd.powerActiveHigh") == 0);
        hold(&mut self.touch, fact!("touch.powerEnableActiveHigh") == 0);
        hold(&mut self.mic, fact!("mic.enableActiveHigh") == 0);
        for latch in &mut self.hold {
            hold(latch, true);
        }
        #[cfg(feature = "ws397")]
        supply::axp2101(&mut Registers(&mut self.bus), false).await;
        #[cfg(feature = "metalio_eink4")]
        supply::metalio_off(&mut Registers(&mut self.bus), &mut Delay).await;
        #[cfg(feature = "papermono")]
        {
            let b = &mut Registers(&mut self.bus);
            if let Some(a) = self.ioe {
                b.expander(a, 5, 0x3034, false).await;
            }
            Timer::after_millis(120).await;
            if b.write(supply::PM, &[0xc, 0xa1]).await.is_some() {
                Timer::after_millis(1000).await;
            }
        }
        if let Some(pin) = &mut self.buttons[6] {
            #[cfg(feature = "picco")]
            if self.wake_held {
                arm_wake(pin, false);
                return;
            }
            wake(pin, fact!("input.powerActiveHigh") != 0).await;
        } else {
            // PaperMono keeps Up as an RTC-capable wake input.
            wake(self.buttons[4].as_mut().unwrap(), false).await;
        }
    }
}

#[cfg(feature = "picco")]
#[unsafe(no_mangle)]
extern "C" fn board_charge_poll(first: bool) -> u8 {
    call(65, first as usize, 0, 0, 0) as u8
}
