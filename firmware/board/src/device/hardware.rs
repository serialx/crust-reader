//! The C3's two clients share SPI2. A single Embassy task owns the bus,
//! pins and open files. Reply before the calling thread releases its borrow.
#[cfg(feature = "esp32c3")]
use crate::device::power::{Battery, Contacts};
#[cfg(feature = "esp32c3")]
use crate::device::{font, probe::BusPins};
use crate::device::{services::updates, sync};
#[cfg(feature = "buffered")]
mod preview;
use core::{cell::Cell, ffi::CStr};
use critical_section::Mutex as Critical;
use crust_drivers::{
    card::Card,
    keys::{Frame, Inbox, Keys},
    sd,
    sensors::Calendar,
};
#[cfg(feature = "esp32c3")]
use crust_drivers::{
    power::{Start, Wake},
    sensors::{self, Sensors},
    x4::Controller,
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
#[cfg(any(
    feature = "esp32c3",
    feature = "onepage",
    feature = "picco",
    feature = "eego_a4"
))]
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    peripherals::ADC1,
};
#[cfg(feature = "esp32c3")]
use esp_hal::{
    i2c::master::{Config as I2cConfig, I2c},
    peripherals::{GPIO0, GPIO1, GPIO2, GPIO20, I2C0},
};
use esp_radio_rtos_driver::semaphore::{SemaphoreHandle as Sem, SemaphoreKind};
#[cfg(feature = "drive")]
pub use preview::drive_active;
#[cfg(feature = "buffered")]
pub use preview::{prepare, serve};

pub(super) struct Panel {
    pub(super) cs: Output<'static>,
    pub(super) dc: Output<'static>,
    #[cfg(feature = "esp32c3")]
    pub(super) reset: Output<'static>,
    #[cfg(feature = "buffered")]
    reset: Option<Output<'static>>,
    pub(super) busy: Input<'static>,
}
#[cfg(feature = "esp32c3")]
pub struct Board {
    #[cfg_attr(feature = "device_control", allow(dead_code))]
    sd_power: Output<'static>,
    sd_cs: Output<'static>,
    panel: Panel,
    spi: BusPins,
    i2c: I2C0<'static>,
    sda: GPIO20<'static>,
    scl: GPIO0<'static>,
    watchdog: esp_hal::peripherals::TIMG1<'static>,
    usb: UsbSerialJtag<'static, Async>,
    power: Input<'static>,
    adc: ADC1<'static>,
    front: GPIO1<'static>,
    side: GPIO2<'static>,
    lpwr: LPWR<'static>,
}

#[cfg(feature = "esp32c3")]
impl Board {
    // Each pass releases both pins, including after a bus error. X4 later
    // uses GPIO20 for USB and GPIO0 for the battery divider.
    async fn probe_score(&mut self, config: I2cConfig) -> u8 {
        let timeout = esp_hal::i2c::master::SoftwareTimeout::Transaction(
            esp_hal::time::Duration::from_millis(6),
        );
        let bus = I2c::new(self.i2c.reborrow(), config.with_software_timeout(timeout))
            .unwrap()
            .with_sda(self.sda.reborrow())
            .with_scl(self.scl.reborrow())
            .into_async();
        Sensors(bus).probe().await
    }
}

#[cfg(feature = "esp32c3")]
pub fn prepare(p: Peripherals) -> (Board, TIMG0<'static>) {
    // Some X4 boards lose power when Power is released without this latch.
    let out = OutputConfig::default();
    let sd_power = Output::new(p.GPIO13, Level::High, out);
    updates::bind(esp_hal::flash::Flash::new(p.FLASH, Default::default()).unwrap());
    crust_board::c3::RADIO.get_or_init(|| crust_board::c3::RadioPorts::new(p.WIFI, p.BT));
    let sd_cs = Output::new(p.GPIO12, Level::High, out);
    let panel = Panel {
        cs: Output::new(p.GPIO21, Level::High, out),
        dc: Output::new(p.GPIO4, Level::High, out),
        reset: Output::new(p.GPIO5, Level::High, out),
        busy: Input::new(p.GPIO6, InputConfig::default()),
    };
    let power = Input::new(p.GPIO3, InputConfig::default().with_pull(Pull::Up));
    let spi = BusPins {
        spi: p.SPI2,
        clock: p.GPIO8,
        input: p.GPIO7,
        data: p.GPIO10,
    };
    (
        Board {
            sd_power,
            sd_cs,
            panel,
            spi,
            i2c: p.I2C0,
            sda: p.GPIO20,
            scl: p.GPIO0,
            adc: p.ADC1,
            front: p.GPIO1,
            side: p.GPIO2,
            lpwr: p.LPWR,
            power,
            usb: UsbSerialJtag::new(p.USB_DEVICE, p.GPIO19, p.GPIO18, Default::default())
                .unwrap()
                .into_async(),
            watchdog: p.TIMG1,
        },
        p.TIMG0,
    )
}

const ERROR: u64 = u64::MAX;
#[derive(Clone, Copy)]
struct Request {
    op: u32,
    slot: usize,
    ptr: usize,
    len: usize,
    arg: u64,
}
impl Request {
    fn path(&self, ptr: usize) -> Option<&str> {
        if ptr == 0 {
            return None;
        }
        // SAFETY: path operations pass a NUL-terminated string borrowed until reply.
        unsafe { CStr::from_ptr(ptr as *const core::ffi::c_char) }
            .to_str()
            .ok()
    }
    fn input(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: input operations lend len initialized bytes until reply.
        unsafe { core::slice::from_raw_parts(self.ptr as *const u8, self.len) }
    }
    fn output(&mut self) -> &mut [u8] {
        if self.len == 0 {
            return &mut [];
        }
        // SAFETY: the calling stack lends exclusive access to len bytes.
        unsafe { core::slice::from_raw_parts_mut(self.ptr as *mut u8, self.len) }
    }
    async fn file<D: sd::BlockWrite>(&mut self, c: &mut Card<D>) -> Option<u64> {
        let id = self.slot;
        let path = || self.path(self.ptr);
        let other = || self.path(self.len);
        Some(match self.op {
            0 => c.open(path()?, self.arg as u32).await.ok()? as u64,
            1 => c.exists(path()?).await as u64,
            2 => c.is_dir(path()?).await as u64,
            3 => c.mkdir(path()?, self.arg != 0).await.is_ok() as u64,
            4 => c.remove(path()?, self.arg != 0).await.is_ok() as u64,
            5 => c.rename(path()?, other()?).await.is_ok() as u64,
            6 => c.replace(path()?, other()?).await.is_ok() as u64,
            7 => c.bytes(),
            8 => c.next(id).await.ok()? as u64,
            9 => c.close(id).await.is_ok() as u64,
            10 => c.read(id, self.output()).await.ok()? as u64,
            11 => c.write(id, self.input()).await.ok()? as u64,
            12 => c.flush(id).await.is_ok() as u64,
            13 => c.seek(id, self.arg).await.is_ok() as u64,
            14 => c.truncate(id, self.arg).await.is_ok() as u64,
            15 => c.position(id),
            16 => c.size(id),
            17 => c.error(id) as u64,
            18 => c.dir(id) as u64,
            19 => {
                let name = c.name(id)?.as_bytes();
                let out = self.output();
                let n = name.len().min(out.len().checked_sub(1)?);
                out[..n].copy_from_slice(&name[..n]);
                out[n] = 0;
                n as u64
            }
            21 => c.atomic(self.path(id)?, self.input()).await.is_ok() as u64,
            20 => c.rename_handle(id, path()?).await.is_ok() as u64,
            22 => u64::from(c.metadata(id).await.map_or(0, |(_, stamp)| stamp)),
            23 => u64::from(c.metadata(id).await.map_or(0, |(cluster, _)| cluster)),
            24 => c.used().await.ok()?,
            _ => return None,
        })
    }
}
static QUEUE: Channel<CriticalSectionRawMutex, Request, 1> = Channel::new();
struct Gate {
    scanned: Sem,
    secret: Sem,
    owner: Sem,
    ready: Sem,
    result: Critical<Cell<u64>>,
}
static GATE: OnceLock<Gate> = OnceLock::new();

fn call(op: u32, slot: usize, ptr: usize, len: usize, arg: u64) -> u64 {
    #[cfg(feature = "power-trace")]
    super::power_trace::request(&op);
    let gate = GATE.try_get().unwrap();
    assert!(gate.owner.take(None));
    let transfer = Request {
        op,
        slot,
        ptr,
        len,
        arg,
    };
    assert!(QUEUE.try_send(transfer).is_ok());
    assert!(gate.ready.take(None));
    let value = critical_section::with(|cs| gate.result.borrow(cs).get());
    gate.owner.give();
    value
}

/// Sole owner of a read-only card handle on a synchronous guest stack.
pub(super) struct CardReader(usize);
impl CardReader {
    pub fn open(path: &CStr) -> Option<Self> {
        let id = call(0, 0, path.as_ptr().addr(), 0, 0);
        (id != ERROR).then_some(Self(id as usize))
    }
    pub fn size(&self) -> usize {
        usize::try_from(call(16, self.0, 0, 0, 0)).unwrap_or(usize::MAX)
    }
    pub fn receive(&mut self, bytes: &mut [u8]) -> Option<usize> {
        let n = call(10, self.0, bytes.as_mut_ptr().addr(), bytes.len(), 0);
        usize::try_from(n).ok()
    }
}
impl Drop for CardReader {
    fn drop(&mut self) {
        call(9, self.0, 0, 0, 0);
    }
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn board_file(
    op: u32,
    id: usize,
    ptr: usize,
    len: usize,
    arg: u64,
) -> u64 {
    call(op, id, ptr, len, arg)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_panel(op: u32, ptr: usize, len: usize, arg: u32) -> u32 {
    let gate = GATE.try_get().unwrap();
    if op == 0 {
        assert!(gate.owner.take(None));
    }
    #[cfg(feature = "esp32c3")]
    let value = call(op + 40, 0, ptr, len, u64::from(arg));
    #[cfg(feature = "buffered")]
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
static KEYS: OnceLock<Critical<core::cell::RefCell<Inbox>>> = OnceLock::new();

// The application is the only waiter. Drop an old notification, then
// block until the next complete pair of ladder samples and Power state.
// The key task publishes even when no contact changed.
pub fn next_sample() {
    let scanned = &GATE.try_get().unwrap().scanned;
    scanned.try_take();
    assert!(scanned.take(None));
}

#[cfg(feature = "esp32c3")]
type Pad = Mutex<CriticalSectionRawMutex, Contacts>;
#[cfg(feature = "esp32c3")]
#[embassy_executor::task]
async fn scan_keys(pad: &'static Pad, mut keys: Keys) {
    let queue = KEYS.get_or_init(|| Critical::new(core::cell::RefCell::new(Inbox::default())));
    loop {
        #[cfg(feature = "power-trace")]
        super::power_trace::scan();
        let raw = pad.lock().await.sample().await;
        let frame = keys.sample(raw, super::millis());
        critical_section::with(|cs| queue.borrow(cs).borrow_mut().push(raw, frame));
        GATE.try_get().unwrap().scanned.give();
        Timer::after_millis(10).await;
    }
}

#[unsafe(no_mangle)]
extern "C" fn board_sample(frame: &mut Frame, advance: bool) -> u32 {
    critical_section::with(|cs| {
        let mut queue = KEYS.try_get().unwrap().borrow(cs).borrow_mut();
        if advance {
            *frame = queue.take();
        }
        let raw = queue.raw();
        u32::from(raw.first) | (u32::from(raw.second) << 16)
    })
}
#[unsafe(no_mangle)]
extern "C" fn board_power_pressed() -> bool {
    critical_section::with(|cs| KEYS.try_get().unwrap().borrow(cs).borrow().raw().power)
}
// Returned by value to HalGPIO::begin, before any display or input call.
#[cfg(feature = "esp32c3")]
#[repr(u8)]
#[derive(Clone, Copy)]
enum Model {
    X3,
    X3Uc8279,
    Ssd1677,
    Uc8179,
    Uc8279,
}

#[cfg(feature = "esp32c3")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Identity {
    model: Model,
    variant: u8,
}

#[cfg(feature = "esp32c3")]
static IDENTITY: OnceLock<Identity> = OnceLock::new();

#[cfg(feature = "esp32c3")]
#[unsafe(no_mangle)]
extern "C" fn board_identity() -> Identity {
    *IDENTITY.try_get().unwrap()
}
#[unsafe(no_mangle)]
extern "C" fn board_battery() -> i32 {
    call(33, 0, 0, 0, 0) as i32
}
#[unsafe(no_mangle)]
extern "C" fn board_capacity() -> u8 {
    (call(63, 0, 0, 0, 0) == 1) as u8
}
#[unsafe(no_mangle)]
extern "C" fn board_usb() -> bool {
    call(60, 0, 0, 0, 0) == 1
}
#[unsafe(no_mangle)]
extern "C" fn board_button_wake() -> bool {
    call(61, 0, 0, 0, 0) == 1
}
#[unsafe(no_mangle)]
extern "C" fn board_retain(click: bool, splash: bool) -> bool {
    call(62, click as usize, 0, 0, splash as u64) == 1
}
#[unsafe(no_mangle)]
extern "C" fn board_park() -> ! {
    call(64, 0, 0, 0, 0);
    unreachable!()
}
#[unsafe(no_mangle)]
extern "C" fn board_imu(op: u32, xy: &mut [f32; 2]) -> bool {
    call(39, op as usize, core::ptr::from_mut(xy).addr(), 0, 0) == 1
}
#[unsafe(no_mangle)]
extern "C" fn board_calendar(t: &mut Calendar) -> bool {
    call(34, 0, core::ptr::from_mut(t).addr(), 0, 0) != 0
}
// SDCardManager chooses 40 MHz for both Xteink boards after init.
#[cfg(feature = "esp32c3")]
fn sd_config() -> Config {
    Config::default().with_frequency(Rate::from_mhz(40))
}
#[cfg(feature = "buffered")]
fn sd_config() -> Config {
    Config::default().with_frequency(Rate::from_mhz(20))
}

impl Panel {
    async fn operation(&mut self, r: Request, bus: &mut Spi<'static, Async>) -> u64 {
        use embedded_hal_async::spi::SpiBus;
        match r.op {
            40 => {
                // BoardConfig::XTEINK_DISPLAY_SPI_HZ. Only change clocks
                // with both chip selects high and no transfer in flight.
                #[cfg(feature = "esp32c3")]
                let clock = Rate::from_mhz(16);
                #[cfg(feature = "buffered")]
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
            #[cfg(feature = "buffered")]
            45 => {
                if let Some(reset) = &mut self.reset {
                    reset.set_level(if r.arg == 0 { Level::Low } else { Level::High });
                }
            }
            #[cfg(feature = "esp32c3")]
            45 => self
                .reset
                .set_level(if r.arg == 0 { Level::Low } else { Level::High }),
            46 => return self.busy.is_high() as u64,
            #[cfg(feature = "buffered")]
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
            #[cfg(feature = "esp32c3")]
            47 | 48 => {
                let timeout = Duration::from_millis(r.arg);
                match IDENTITY.try_get().unwrap().model {
                    Model::Ssd1677 => {
                        if r.op == 48 {
                            let _ =
                                with_timeout(Duration::from_millis(20), self.busy.wait_for_high())
                                    .await;
                        }
                        return with_timeout(timeout, self.busy.wait_for_low())
                            .await
                            .is_ok() as u64;
                    }
                    Model::Uc8179 | Model::Uc8279 => {
                        // A late BUSY_N assertion must not lose the next RAM write.
                        Timer::after_millis(1).await;
                        self.busy.wait_for_high().await;
                    }
                    Model::X3 | Model::X3Uc8279 => {
                        if r.op == 47 {
                            let _ =
                                with_timeout(Duration::from_millis(1000), self.busy.wait_for_low())
                                    .await;
                        }
                        return with_timeout(timeout, self.busy.wait_for_high())
                            .await
                            .is_ok() as u64;
                    }
                }
            }
            49 => Timer::after_micros(r.arg).await,
            _ => return 0,
        }
        1
    }
}

#[cfg(feature = "esp32c3")]
#[embassy_executor::task]
pub async fn serve(mut b: Board, spawner: embassy_executor::Spawner) {
    GATE.get_or_init(|| Gate {
        scanned: sync::binary(),
        secret: Sem::new(SemaphoreKind::Mutex),
        owner: Sem::new(SemaphoreKind::RecursiveMutex),
        ready: sync::binary(),
        result: Critical::new(Cell::new(0)),
    });
    let (stored, read_ok) = updates::settings(stored_board).unwrap_or((None, false));
    let saved = updates::settings(|s| s.clock_floor()).and_then(Result::ok);
    let settings_ready = read_ok && saved.is_some();
    let mut floor = crust_board::clock_floor::ClockFloor::new(saved.flatten().unwrap_or(0));
    let config = I2cConfig::default().with_frequency(Rate::from_khz(400));
    let board = if let Some(board) = stored {
        board
    } else {
        let a = b.probe_score(config).await;
        Timer::after_millis(2).await;
        let detected = sensors::identify(a, b.probe_score(config).await);
        if let Some(board) = detected
            && !cfg!(feature = "client_probe")
            && !updates::settings(|nvs| nvs.cache_device(board.code())).is_some_and(|r| r.is_ok())
        {
            esp_println::println!("Board cache unavailable");
        }
        detected.unwrap_or(sensors::Board::X4)
    };
    let x3 = board == sensors::Board::X3;
    esp_println::println!("Board {:?}", board);
    let mut adc = AdcConfig::new();
    let front = adc.enable_pin(b.front, Attenuation::_11dB);
    let side = adc.enable_pin(b.side, Attenuation::_11dB);
    let mut battery = if x3 {
        Battery::Gauge(Sensors(
            I2c::new(b.i2c, config)
                .unwrap()
                .with_sda(b.sda)
                .with_scl(b.scl)
                .into_async(),
        ))
    } else {
        Battery::Divider {
            usb: Input::new(b.sda, InputConfig::default()),
            pin: adc.enable_pin_with_cal(b.scl, Attenuation::_11dB).ok(),
        }
    };
    let mut contacts = Contacts {
        adc: Adc::new(b.adc, adc).unwrap().into_async(),
        front,
        side,
        button: b.power,
    };
    let mut keys = Keys::default();
    let usb = battery.usb().await;
    let boot = contacts.boot(&mut keys, usb).await;
    #[cfg(feature = "power-trace")]
    esp_println::println!(
        "PWR battery={:?} charging={}",
        battery.percent(&mut contacts.adc).await,
        usb
    );
    esp_println::println!("Wake {:?} held={}", boot.cause, boot.verified);
    let mut inbox = Inbox::default();
    if boot.cause == Wake::Power {
        // The app's initial poll consumes the held wake chord, never a second press.
        let mut initial = boot.keys;
        initial.pressed = initial.down;
        inbox.push(contacts.sample().await, initial);
    }
    KEYS.get_or_init(|| Critical::new(core::cell::RefCell::new(inbox)));
    if let Battery::Gauge(gauge) = &mut battery {
        gauge.start_clock().await;
        #[cfg(feature = "device_control")]
        if let (Some(soc), Some(mv)) = (gauge.gauge(0x2c).await, gauge.gauge(8).await) {
            esp_println::println!("Gauge percent={soc} millivolts={mv}");
        }
    }
    static PAD: static_cell::StaticCell<Pad> = static_cell::StaticCell::new();
    let pad: &'static Pad = PAD.init(Mutex::new(contacts));
    spawner.spawn(scan_keys(pad, keys).unwrap());
    spawner.spawn(super::console::receive(b.usb).unwrap());
    let (model, variant) = if x3 {
        (
            if b.spi.detect_x3(&mut b.panel).await {
                Model::X3Uc8279
            } else {
                Model::X3
            },
            0,
        )
    } else {
        let controller = b.spi.detect(&mut b.panel).await;
        esp_println::println!("X4 panel {:?}", controller);
        match controller {
            Controller::Ssd1677 => (Model::Ssd1677, 0),
            Controller::Uc8179(id) => (Model::Uc8179, id),
            Controller::Uc8279(id) => (Model::Uc8279, id),
        }
    };
    IDENTITY.get_or_init(|| Identity { model, variant });
    let mut slots = crust_drivers::font::Slots::default();
    let mut imu = None;
    let mut capacity = crust_drivers::capacity::Capacity::default();
    let bus = Mutex::<CriticalSectionRawMutex, _>::new(b.spi.start());
    sd::send_init_clocks(&mut *bus.lock().await).await.unwrap();
    let card = sd::SpiSdCard::new(SpiDevice::new(&bus, b.sd_cs), Delay).await;
    bus.lock().await.apply_config(&sd_config()).unwrap();
    let mut storage = match card {
        Ok(device) => match crust_drivers::card::mount(device).await {
            Ok(card) => Some(card),
            Err(e) => {
                esp_println::println!("SD mount {e:?}");
                None
            }
        },
        Err(e) => {
            esp_println::println!("SD init {e:?}");
            None
        }
    };
    esp_println::println!("SD mounted {}", storage.is_some());
    if let Some(card) = storage.as_ref() {
        esp_println::println!("SD format={} bytes={}", card.format(), card.bytes());
    }
    #[cfg(feature = "card_check")]
    {
        use crust_drivers::card::check;
        let start = super::millis();
        let result = match storage.as_mut() {
            Some(card) => {
                check::run(card, |pass| {
                    esp_println::println!(
                        "SD check read {pass}/8 ms={}",
                        super::millis().wrapping_sub(start)
                    );
                })
                .await
            }
            None => Err(check::Failure::Open),
        };
        esp_println::println!(
            "SD check restored {result:?} ms={}",
            super::millis().wrapping_sub(start)
        );
        if result.is_err() {
            core::future::pending::<()>().await;
        }
    }
    if !cfg!(feature = "client_probe")
        && let Some(report) = super::protection::previous()
    {
        esp_println::println!("Previous failure {:?}", report.cause);
        let mut data = [0; 128];
        if let Some(card) = storage.as_mut()
            && let Some(n) = report.report(&mut data)
            && card.atomic("/crash_report.txt", &data[..n]).await.is_ok()
        {
            super::protection::stored();
        }
    }
    super::bluetooth::init();
    spawner.spawn(super::bluetooth::serve().unwrap());
    super::protection::arm(b.watchdog);
    super::start_guest(storage.is_some());
    loop {
        let mut r = QUEUE.receive().await;
        let value = match r.op {
            // The measurement image cannot create, replace or modify card
            // files, provision a secret, save a clock floor or confirm OTA.
            #[cfg(feature = "client_probe")]
            0 if r.arg != 0 => ERROR,
            #[cfg(feature = "client_probe")]
            3..=6 | 11 | 14 | 21 | CONFIRM_START | 37 | 38 | 52 | 53
                if cfg!(feature = "client_probe") =>
            {
                0
            }
            0..=29 => match storage.as_mut() {
                Some(c) => r.file(c).await.unwrap_or(ERROR),
                None => ERROR,
            },
            CONFIRM_START => (settings_ready && updates::confirm()) as u64,
            33 => battery
                .percent(&mut pad.lock().await.adc)
                .await
                .map_or(ERROR, u64::from),
            34 if x3 && r.slot == 1 => {
                if let Battery::Gauge(gauge) = &mut battery {
                    // SAFETY: board_set_calendar lends this initialized value until reply.
                    let date = unsafe { *(r.ptr as *const Calendar) };
                    gauge.set_calendar(date, r.arg as u8).await as u64
                } else {
                    0
                }
            }
            34 if x3 => {
                if let Battery::Gauge(gauge) = &mut battery
                    && let Some(date) = gauge.calendar().await
                {
                    // SAFETY: board_calendar lends a unique Calendar until reply.
                    unsafe { (r.ptr as *mut Calendar).write(date) };
                    1
                } else {
                    0
                }
            }
            34 => 0,
            35..=38 => settings_request(&mut r, &mut floor),
            39 if x3 => {
                let Battery::Gauge(sensors) = &mut battery else {
                    unreachable!()
                };
                let ok = match (r.slot, imu) {
                    (0, _) => {
                        imu = sensors.begin_imu().await;
                        imu.is_some()
                    }
                    (1, Some(addr)) => sensors.sleep_imu(addr).await,
                    (2, Some(addr)) => sensors.wake_imu(addr).await,
                    (3, Some(_)) => true,
                    (4, Some(addr)) => {
                        if let Some(xy) = sensors.rotation(addr).await {
                            // SAFETY: board_imu lends the caller's two floats to this request.
                            unsafe { (r.ptr as *mut [f32; 2]).write(xy) };
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                };
                u64::from(ok)
            }
            39 => 0,
            40..=49 => b.panel.operation(r, &mut *bus.lock().await).await,
            50..=54 => font::access(|mut region| {
                let offset = r.slot as u32;
                match r.op {
                    50 => region.capacity() as u64,
                    51 => u64::from(slots.read(&mut region, offset, r.output())),
                    52 => u64::from(slots.erase(&mut region, offset, r.len as u32)),
                    53 => u64::from(slots.write(&mut region, offset, r.input())),
                    _ => u64::from(font::map(&mut slots, offset, r.len as u32)),
                }
            }),
            55 => u64::from(font::unmap(&mut slots, r.slot as u32)),
            60 => battery.usb().await as u64,
            61 => (boot.cause == Wake::Power) as u64,
            62 if boot.start(r.slot != 0, r.arg != 0) != Start::Park => {
                (boot.start(r.slot != 0, r.arg != 0) == Start::Retain) as u64
            }
            63 => match &mut battery {
                Battery::Gauge(gauge) => {
                    capacity.poll(gauge, &mut Delay, super::millis()).await as u64
                }
                Battery::Divider { .. } => 0,
            },
            62 if cfg!(feature = "device_control") => 0, // Diagnostic resets must always get back to the control prompt.
            62 | 64 => {
                if let Some(card) = storage.take()
                    && card.shutdown().await.is_err()
                {
                    esp_println::println!("SD shutdown failed, continuing to sleep");
                }
                super::console::shutdown().await;
                super::protection::disarm();
                #[cfg(feature = "device_control")]
                {
                    let _ = b.lpwr;
                    esp_println::println!("[{}] [INF] [SLPD] restarting", super::millis());
                    Timer::after_millis(50).await;
                    super::board_restart()
                }
                #[cfg(not(feature = "device_control"))]
                {
                    esp_println::println!("[{}] [DBG] [MAIN] Entering deep sleep", super::millis());
                    super::power::park(
                        b.lpwr,
                        &mut b.sd_power,
                        &mut b.panel.reset,
                        &mut pad.lock().await.button,
                    )
                    .await
                }
            }
            _ => ERROR,
        };
        let gate = GATE.try_get().unwrap();
        critical_section::with(|cs| gate.result.borrow(cs).set(value));
        gate.ready.give();
    }
}

const CONFIRM_START: u32 = 30;

pub(super) fn confirm_start() {
    if call(CONFIRM_START, 0, 0, 0, 0) != 1 {
        esp_println::println!("Startup confirmation failed");
    }
}

#[cfg(feature = "esp32c3")]
fn stored_board(nvs: &mut updates::Nvs<'_>) -> (Option<sensors::Board>, bool) {
    let mut valid = true;
    let mut read = |value: Result<Option<u8>, _>| match value {
        Ok(code) => code,
        Err(_) => {
            esp_println::println!("Board setting unavailable");
            valid = false;
            None
        }
    };
    let board = sensors::Board::stored(read(nvs.device_override()), || read(nvs.detected_device()));
    (board, valid)
}

#[unsafe(no_mangle)]
extern "C" fn xp_secret_lock() {
    assert!(GATE.try_get().unwrap().secret.take(None));
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_unlock() {
    GATE.try_get().unwrap().secret.give();
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_open(handle: &mut u32) -> bool {
    *handle = 1;
    call(35, 0, 0, 0, 0) != 0
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_read(handle: u32, out: &mut [u8; 32], len: &mut usize) -> u8 {
    if handle != 1 {
        return 2;
    }
    let status = call(36, 0, core::ptr::from_mut(out).addr(), 32, 0) as u8;
    if status == 0 {
        *len = 32;
    }
    status
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_random(out: &mut [u8; 32]) {
    for p in out.as_chunks_mut::<4>().0 {
        p.copy_from_slice(&super::board_random().to_ne_bytes());
    }
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_write(handle: u32, data: &[u8; 32]) -> bool {
    handle == 1 && call(37, 0, data.as_ptr().addr(), 32, 0) == 1
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_commit(handle: u32) -> bool {
    // Settings::provision commits synchronously before returning success.
    handle == 1
}
#[unsafe(no_mangle)]
extern "C" fn xp_secret_close(_handle: u32) {}

#[unsafe(no_mangle)]
extern "C" fn board_clock_floor(seconds: i64, ram: bool) -> i64 {
    call(38, usize::from(ram), 0, 0, seconds as u64) as i64
}

#[unsafe(no_mangle)]
extern "C" fn board_set_calendar(t: &Calendar, weekday: u8) -> bool {
    call(34, 1, core::ptr::from_ref(t).addr(), 0, u64::from(weekday)) == 1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_font(op: u32, offset: u32, address: usize, length: u32) -> u32 {
    call(op + 50, offset as usize, address, length as usize, 0) as u32
}

fn settings_request(r: &mut Request, floor: &mut crust_board::clock_floor::ClockFloor) -> u64 {
    match r.op {
        35 => updates::settings(|_| ()).is_some() as u64,
        36 => match updates::settings(|s| s.device_secret()).and_then(Result::ok) {
            Some(Some(bytes)) => {
                r.output().copy_from_slice(&bytes);
                0
            }
            Some(None) => 1,
            None => 2,
        },
        37 => updates::settings(|s| s.provision(r.input().try_into().unwrap()))
            .is_some_and(|r| r.is_ok()) as u64,
        38 if r.slot == 1 => floor.observe(r.arg as i64) as u64,
        38 => {
            if !floor.save(r.arg as i64, |seconds| {
                updates::settings(|nvs| nvs.raise_clock_floor(seconds))
                    .is_some_and(|result| result.is_ok())
            }) {
                esp_println::println!("Clock floor write failed");
            }
            floor.saved() as u64
        }
        _ => unreachable!(),
    }
}
