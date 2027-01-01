//! A fixed board owns the display, the media transport and one set of input
//! peripherals. The guest and file commands use the same rendezvous as C3.
use super::*;
use crate::device::{console, heap};
use crust_drivers::{
    keys::Sample,
    power::{Boot, PreviewWake, Start, Wake},
};
use esp_hal::{
    gpio::{Event, WakeupConfig},
    rtc_cntl::{
        SocResetReason, WakeupSource,
        sleep::{LowPower, RtcSleepConfig},
    },
};

include!(concat!(env!("CRUST_NATIVE"), "/wiring.rs"));

// Esp.cpp:280-283 and AboutHardware.cpp:23 use esp_chip_info_t.revision.
#[unsafe(no_mangle)]
extern "C" fn board_chip_revision() -> u16 {
    esp_hal::efuse::chip_revision().combined()
}

#[cfg(feature = "esp32c61")]
mod onepage;
#[cfg(feature = "esp32c61")]
use onepage::{Devices, connect};

#[cfg(feature = "esp32s3")]
mod s3;
#[cfg(feature = "esp32s3")]
use s3::{Devices, connect};
#[cfg(feature = "sdmmc")]
mod native;

#[cfg(feature = "drive")]
mod usb;
#[cfg(feature = "drive")]
pub use usb::active as drive_active;

#[cfg(any(feature = "x4pro", feature = "x4c", feature = "eego_a4"))]
mod vcom;

pub const PANEL_HZ: u32 = match fact!("displaySpiHz") {
    0 => 20_000_000,
    hz => hz,
};
type Bus = Mutex<CriticalSectionRawMutex, Spi<'static, Async>>;
type Pad = Mutex<CriticalSectionRawMutex, Devices>;

pub struct Board {
    watchdog: esp_hal::peripherals::TIMG1<'static>,
    lpwr: LPWR<'static>,
    devices: Devices,
    panel: Panel,
    spi: Spi<'static, Async>,
    #[cfg(not(feature = "drive"))]
    usb: UsbSerialJtag<'static, Async>,
    #[cfg(feature = "drive")]
    usb: usb::Ports,
    #[cfg(not(feature = "sdmmc"))]
    sd_cs: Output<'static>,
    #[cfg(feature = "eego_a4")]
    card_spi: Spi<'static, Async>,
    #[cfg(feature = "sdmmc")]
    native: native::Native,
}

fn up(pin: impl esp_hal::gpio::InputPin + 'static) -> Input<'static> {
    Input::new(pin, InputConfig::default().with_pull(Pull::Up))
}

fn drive(pin: impl esp_hal::gpio::OutputPin + 'static, high: bool) -> Output<'static> {
    Output::new(pin, Level::from(high), OutputConfig::default())
}

pub fn prepare(p: Peripherals) -> (Board, TIMG0<'static>) {
    connect(p)
}

#[embassy_executor::task]
async fn scan(pad: &'static Pad) {
    let mut keys = crust_drivers::keys::Digital::default();
    let queue = KEYS.try_get().unwrap();
    loop {
        let buttons = pad.lock().await.sample().await;
        let frame = keys.buttons(
            buttons,
            super::super::millis(),
            fact!("inputStyle"),
            SHARED_POWER.load(core::sync::atomic::Ordering::Relaxed),
        );
        let raw = Sample {
            first: u16::from(buttons),
            second: 4095,
            power: buttons & 64 != 0,
        };
        critical_section::with(|cs| queue.borrow(cs).borrow_mut().push(raw, frame));
        GATE.try_get().unwrap().scanned.give();
        Timer::after_millis(10).await;
    }
}

async fn wake(pin: &mut Input<'static>, high: bool) {
    while pin.is_high() == high {
        Timer::after_millis(50).await;
    }
    arm_wake(pin, high);
}

fn arm_wake(pin: &mut Input<'static>, high: bool) {
    pin.apply_wakeup_config(&WakeupConfig::default().with_low_power_path(true))
        .unwrap();
    pin.listen(if high {
        Event::HighLevel
    } else {
        Event::LowLevel
    });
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

async fn boot(devices: &mut Devices) -> Boot {
    let reset = esp_hal::system::reset_reason();
    let source = esp_hal::rtc_cntl::wakeup_cause();
    let pressed = source.contains(WakeupSource::Gpio);
    #[cfg(feature = "esp32s3")]
    let pressed = pressed || source.contains(WakeupSource::Ext1);
    let usb = devices.usb().await;
    let cold = cfg!(any(
        feature = "x4pro",
        feature = "x4c",
        feature = "sticky",
        feature = "papermono",
        feature = "metalio_eink4"
    ));
    // SAFETY: the shared wake decision takes seven values and retains nothing.
    let code = unsafe {
        xp_hal_wake_reason(
            reset == Some(SocResetReason::CoreDeepSleep),
            pressed,
            source.iter().next().is_none(),
            reset == Some(SocResetReason::ChipPowerOn),
            reset.is_none(),
            usb,
            cold,
        )
    };
    let cause = match code {
        0 => Wake::Power,
        1 => Wake::Flash,
        2 => Wake::Usb,
        _ => Wake::Other,
    };
    let mut keys = Keys::default();
    let start = super::super::millis();
    let first = devices.sample().await;
    let verify = crust_drivers::power::Verify::new(start, first & 64 != 0);
    let (keys, verified) = loop {
        let raw = devices.sample().await;
        let now = super::super::millis();
        let frame = keys.buttons(raw, now);
        if now.wrapping_sub(start) >= 10 && !keys.pending() {
            if cfg!(any(feature = "papermono", feature = "metalio_eink4")) {
                break (frame, true);
            }
            if cause != Wake::Power {
                break (frame, false);
            }
            if let crust_drivers::power::Check::Done(held) = verify.contact(raw & 64 != 0, now) {
                break (frame, held);
            }
        }
        Timer::after_millis(5).await;
    };
    Boot {
        cause,
        verified,
        keys,
    }
}

#[embassy_executor::task]
pub async fn serve(mut b: Board, spawner: embassy_executor::Spawner) {
    GATE.get_or_init(|| Gate {
        secret: Sem::new(SemaphoreKind::Mutex),
        owner: Sem::new(SemaphoreKind::RecursiveMutex),
        ready: sync::binary(),
        scanned: sync::binary(),
        result: Critical::new(Cell::new(0)),
    });
    #[cfg(feature = "drive")]
    spawner.spawn(usb::serial(b.usb).unwrap());
    #[cfg(not(feature = "drive"))]
    spawner.spawn(console::receive(b.usb).unwrap());
    b.devices.begin().await;
    let boot = boot(&mut b.devices).await;
    let mut inbox = Inbox::default();
    inbox.push(
        Sample {
            first: u16::from(boot.keys.down),
            second: 4095,
            power: boot.keys.down & 64 != 0,
        },
        boot.keys,
    );
    KEYS.get_or_init(|| Critical::new(core::cell::RefCell::new(inbox)));
    static PAD: static_cell::StaticCell<Pad> = static_cell::StaticCell::new();
    let pad: &'static Pad = PAD.init(Mutex::new(b.devices));
    spawner.spawn(scan(pad).unwrap());
    let bus = Bus::new(b.spi);
    let stored = updates::settings(|s| s.clock_floor()).and_then(Result::ok);
    let mut floor = crust_board::clock_floor::ClockFloor::new(stored.flatten().unwrap_or(0));
    #[cfg(feature = "sdmmc")]
    let mut storage = b.native.mount(pad).await;
    #[cfg(feature = "eego_a4")]
    let card_bus = &Bus::new(b.card_spi);
    #[cfg(any(feature = "sticky", feature = "onepage"))]
    let card_bus = &bus;
    #[cfg(not(feature = "sdmmc"))]
    let mut cs = b.sd_cs;
    #[cfg(not(feature = "sdmmc"))]
    let mut storage = {
        let mut tries = if cfg!(feature = "onepage") { 5 } else { 1 };
        loop {
            tries -= 1;
            let mut spi = card_bus.lock().await;
            let init = Config::default().with_frequency(Rate::from_khz(400));
            spi.apply_config(&init).unwrap();
            let ready = sd::send_init_clocks(&mut *spi).await.is_ok();
            drop(spi);
            let mut card = None;
            if ready
                && let Ok(device) =
                    sd::SpiSdCard::new(SpiDevice::new(card_bus, &mut cs), Delay).await
            {
                card_bus.lock().await.apply_config(&sd_config()).unwrap();
                card = crust_drivers::card::mount(device).await.ok();
            }
            if card.is_some() || tries == 0 {
                break card;
            }
            Timer::after_millis(80).await;
        }
    };
    if let Some(report) = super::super::protection::previous() {
        let mut data = [0; 128];
        if let Some(card) = storage.as_mut()
            && let Some(n) = report.report(&mut data)
            && card.atomic("/crash_report.txt", &data[..n]).await.is_ok()
        {
            super::super::protection::stored();
        }
    }
    super::super::bluetooth::init();
    spawner.spawn(super::super::bluetooth::serve().unwrap());
    super::super::protection::arm(b.watchdog);
    super::super::start_guest(storage.is_some());
    loop {
        let mut r = QUEUE.receive().await;
        if r.op == 62 {
            let board = if cfg!(feature = "picco") {
                PreviewWake::Picco {
                    plugged: boot.cause == Wake::Power
                        && !boot.verified
                        && r.slot == 0
                        && pad.lock().await.usb().await,
                }
            } else if cfg!(any(feature = "papermono", feature = "metalio_eink4")) {
                PreviewWake::ManagedButton
            } else if cfg!(feature = "drive") {
                PreviewWake::Drive
            } else {
                PreviewWake::SerialOnly
            };
            let start = boot.preview_start(board, r.slot != 0, r.arg != 0);
            if start != Start::Park {
                reply((start == Start::Retain) as u64);
                continue;
            }
        }
        let value = match r.op {
            0..=29 => match storage.as_mut() {
                Some(c) => r.file(c).await.unwrap_or(ERROR),
                None => ERROR,
            },
            CONFIRM_START => (stored.is_some() && updates::confirm()) as u64,
            33 => pad.lock().await.battery().await.map_or(ERROR, u64::from),
            #[cfg(feature = "esp32s3")]
            34 if r.slot == 1 => {
                // SAFETY: board_set_calendar lends one initialized value until reply.
                let date = unsafe { *(r.ptr as *const Calendar) };
                pad.lock().await.set_calendar(date, r.arg as u8).await as u64
            }
            #[cfg(feature = "esp32s3")]
            34 => {
                if let Some(date) = pad.lock().await.calendar().await {
                    // SAFETY: board_calendar lends a unique Calendar until reply.
                    unsafe { (r.ptr as *mut Calendar).write(date) };
                    1
                } else {
                    0
                }
            }
            #[cfg(feature = "esp32s3")]
            39 => pad.lock().await.imu(&r).await as u64,
            35..=38 => settings_request(&mut r, &mut floor),
            #[cfg(any(feature = "sticky", feature = "metalio_eink4"))]
            63 => pad.lock().await.load_capacity().await as u64,
            #[cfg(feature = "papermono")]
            45 => pad.lock().await.panel_reset(r.arg != 0).await.is_some() as u64,
            40..=49 => b.panel.operation(r, &mut *bus.lock().await).await,
            #[cfg(feature = "esp32s3")]
            50..=52 => input(pad, r).await,
            #[cfg(any(feature = "x4pro", feature = "x4c", feature = "eego_a4"))]
            55 => vcom::request(&mut b.panel, &mut *bus.lock().await, r).await,
            #[cfg(feature = "picco")]
            65 => pad.lock().await.charge_poll(r.slot != 0).await,
            60 => pad.lock().await.usb().await as u64,
            61 => (boot.cause == Wake::Power) as u64,
            #[cfg(feature = "drive")]
            70 => match storage.take() {
                Some(card) => usb::begin(card, pad, &mut b.panel, &bus).await,
                None => 0,
            },
            62 | 64 => {
                if let Some(card) = storage.take()
                    && card.shutdown().await.is_err()
                {
                    esp_println::println!("SD shutdown failed");
                }
                #[cfg(feature = "sdmmc")]
                {
                    drop(storage);
                    b.native.park();
                }
                #[cfg(not(feature = "drive"))]
                console::shutdown().await;
                super::super::protection::disarm();
                pad.lock().await.park(&mut b.panel).await;
                LowPower::new(b.lpwr).sleep_deep(RtcSleepConfig::deep())
            }
            _ => 0,
        };
        reply(value);
    }
}
fn reply(value: u64) {
    let gate = GATE.try_get().unwrap();
    critical_section::with(|cs| gate.result.borrow(cs).set(value));
    gate.ready.give();
}

#[unsafe(no_mangle)]
extern "C" fn board_light(op: u8, brightness: u8, warmth: u8) -> bool {
    call(
        50,
        op as usize,
        0,
        0,
        u64::from(brightness) | (u64::from(warmth) << 8),
    ) == 1
}
#[cfg(feature = "metalio_eink4")]
#[unsafe(no_mangle)]
extern "C" fn board_haptic(op: u8, value: u8) -> bool {
    call(51, op as usize, 0, 0, u64::from(value)) == 1
}

#[cfg(feature = "esp32s3")]
#[unsafe(no_mangle)]
extern "C" fn board_touch(frame: &mut crust_drivers::peripherals::touch::Events, suppress: bool) {
    call(
        52,
        suppress as usize,
        core::ptr::from_mut(frame).addr(),
        0,
        0,
    );
}

#[cfg(feature = "esp32s3")]
async fn input(pad: &Pad, r: Request) -> u64 {
    match r.op {
        #[cfg(feature = "esp32s3")]
        50 => {
            pad.lock()
                .await
                .light(r.slot == 0, r.arg as u8, (r.arg >> 8) as u8)
                .await as u64
        }
        #[cfg(feature = "metalio_eink4")]
        51 => pad
            .lock()
            .await
            .motor
            .command(r.slot, r.arg as u8, super::super::millis()) as u64,
        #[cfg(feature = "esp32s3")]
        52 => pad.lock().await.read_touch(&r),
        _ => 0,
    }
}

static SHARED_POWER: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "esp32s3")]
#[unsafe(no_mangle)]
extern "C" fn board_shared_power(enabled: bool) {
    SHARED_POWER.store(enabled, core::sync::atomic::Ordering::Relaxed);
}
