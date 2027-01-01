//! The C3's two clients share SPI2. A single Embassy task owns the bus,
//! pins and open files. Reply before the calling thread releases its borrow.
#[cfg(feature = "esp32c3")]
use crate::device::power::{self, Battery, Contacts};
use crate::device::sync;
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
#[cfg(feature = "esp32c3")]
use esp_hal::{
    i2c::master::{Config as I2cConfig, I2c},
    peripherals::{GPIO0, GPIO1, GPIO2, GPIO20, I2C0},
};
#[cfg(any(feature = "esp32c3", feature = "onepage", feature = "picco", feature = "eego_a4"))]
use esp_hal::{analog::adc::{Adc, AdcConfig, Attenuation}, peripherals::ADC1};
use esp_radio_rtos_driver::semaphore::{SemaphoreHandle as Sem, SemaphoreKind};
#[cfg(feature = "buffered")]
pub use preview::{prepare, serve};

struct Panel {
    cs: Output<'static>,
    dc: Output<'static>,
    #[cfg(feature = "esp32c3")]
    reset: Output<'static>,
    #[cfg(feature = "buffered")]
    reset: Option<Output<'static>>,
    busy: Input<'static>,
}
#[cfg(feature = "esp32c3")]
pub struct Board {
    flash: esp_hal::flash::Flash<'static, esp_hal::Blocking>,
    sd_power: Output<'static>,
    sd_cs: Output<'static>,
    panel: Panel,
    spi: Spi<'static, Async>,
    i2c: I2C0<'static>,
    sda: GPIO20<'static>,
    scl: GPIO0<'static>,
    usb: UsbSerialJtag<'static, Async>,
    power: Input<'static>,
    adc: ADC1<'static>,
    front: GPIO1<'static>,
    side: GPIO2<'static>,
    lpwr: LPWR<'static>,
}
#[cfg(feature = "esp32c3")]
pub fn prepare(p: Peripherals) -> (Board, TIMG0<'static>) {
    crust_board::c3::RADIO.get_or_init(|| crust_board::c3::RadioPorts::new(p.WIFI, p.BT));
    let out = OutputConfig::default();
    let sd_power = Output::new(p.GPIO13, Level::High, out);
    let sd_cs = Output::new(p.GPIO12, Level::High, out);
    let panel = Panel {
        cs: Output::new(p.GPIO21, Level::High, out),
        dc: Output::new(p.GPIO4, Level::High, out),
        reset: Output::new(p.GPIO5, Level::High, out),
        busy: Input::new(p.GPIO6, InputConfig::default()),
    };
    let power = Input::new(p.GPIO3, InputConfig::default().with_pull(Pull::Up));
    let spi = Spi::new(
        p.SPI2,
        Config::default().with_frequency(Rate::from_khz(400)),
    )
    .unwrap()
    .with_sck(p.GPIO8)
    .with_miso(p.GPIO7)
    .with_mosi(p.GPIO10)
    .into_async();
    (
        Board {
            flash: esp_hal::flash::Flash::new(p.FLASH, Default::default()).unwrap(),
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
    fn settings(&mut self, settings: &mut Option<Nvs<'_>>) -> u64 {
        match self.op {
            35 => settings.is_some() as u64,
            36 => match settings.as_mut().and_then(|s| s.device_secret().ok()) {
                Some(Some(bytes)) => {
                    self.output().copy_from_slice(&bytes);
                    0
                }
                Some(None) => 1,
                None => 2,
            },
            37 => settings
                .as_mut()
                .is_some_and(|s| s.provision(self.input().try_into().unwrap()).is_ok())
                as u64,
            38 => {
                if let Some(nvs) = settings.as_mut() {
                    if self.arg > 0 && nvs.raise_clock_floor(self.arg as i64).is_err() {
                        esp_println::println!("Clock floor write failed");
                    }
                    nvs.clock_floor().ok().flatten().unwrap_or(0) as u64
                } else {
                    0
                }
            }
            _ => ERROR,
        }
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
    secret: Sem,
    owner: Sem,
    ready: Sem,
    result: Critical<Cell<u64>>,
}
static GATE: OnceLock<Gate> = OnceLock::new();

fn call(op: u32, slot: usize, ptr: usize, len: usize, arg: u64) -> u64 {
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

#[unsafe(no_mangle)]
unsafe extern "C" fn board_file(op: u32, id: usize, ptr: usize, len: usize, arg: u64) -> u64 {
    call(op, id, ptr, len, arg)
}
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
static KEYS: OnceLock<Critical<core::cell::RefCell<Inbox>>> = OnceLock::new();

#[cfg(feature = "esp32c3")]
type Pad = Mutex<CriticalSectionRawMutex, Contacts>;
#[cfg(feature = "esp32c3")]
#[embassy_executor::task]
async fn scan_keys(pad: &'static Pad, mut keys: Keys) {
    let queue = KEYS.get_or_init(|| Critical::new(core::cell::RefCell::new(Inbox::default())));
    loop {
        let raw = pad.lock().await.sample().await;
        let frame = keys.sample(raw, super::millis());
        critical_section::with(|cs| queue.borrow(cs).borrow_mut().push(raw, frame));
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
#[unsafe(no_mangle)]
extern "C" fn board_x3() -> bool {
    call(32, 0, 0, 0, 0) != 0
}
#[unsafe(no_mangle)]
extern "C" fn board_battery() -> i32 {
    call(33, 0, 0, 0, 0) as i32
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
            47 | 48 => {
                let timeout = Duration::from_millis(r.arg);
                #[cfg(feature = "buffered")]
                if r.op == 47 && r.slot != 0 {
                    return with_timeout(timeout, self.busy.wait_for_low())
                        .await
                        .is_ok() as u64;
                }
                if r.op == 47 {
                    let _ =
                        with_timeout(Duration::from_millis(1000), self.busy.wait_for_low()).await;
                }
                return with_timeout(timeout, self.busy.wait_for_high())
                    .await
                    .is_ok() as u64;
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
        secret: Sem::new(SemaphoreKind::Mutex),
        owner: Sem::new(SemaphoreKind::RecursiveMutex),
        ready: sync::binary(),
        result: Critical::new(Cell::new(0)),
    });
    let config = I2cConfig::default().with_frequency(Rate::from_khz(400));
    // The same pins become the divider and USB input on the X4. Borrow
    // them for the two probes, then give them to the selected driver.
    let detect = {
        let mut probe = Sensors(
            I2c::new(b.i2c.reborrow(), config)
                .unwrap()
                .with_sda(b.sda.reborrow())
                .with_scl(b.scl.reborrow())
                .into_async(),
        );
        let a = probe.probe().await;
        Timer::after_millis(2).await;
        sensors::identify(a, probe.probe().await)
    };
    let mut settings = nvs(&mut b.flash);
    let x3 = settings
        .as_mut()
        .map_or(detect == Some(sensors::Board::X3), |s| {
            select_board(s, detect)
        });
    esp_println::println!("Board {:?}", detect);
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
    let boot = contacts.boot(&mut keys, battery.usb().await).await;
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
    }
    static PAD: static_cell::StaticCell<Pad> = static_cell::StaticCell::new();
    let pad: &'static Pad = PAD.init(Mutex::new(contacts));
    spawner.spawn(scan_keys(pad, keys).unwrap());
    spawner.spawn(super::console::receive(b.usb).unwrap());
    let mut imu = None;
    let bus = Mutex::<CriticalSectionRawMutex, _>::new(b.spi);
    sd::send_init_clocks(&mut *bus.lock().await).await.unwrap();
    let card = sd::SpiSdCard::new(SpiDevice::new(&bus, b.sd_cs), Delay).await;
    bus.lock().await.apply_config(&sd_config()).unwrap();
    let mut storage = match card {
        Ok(device) => match Card::mount(device).await {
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
    super::start_guest(storage.is_some());
    loop {
        let mut r = QUEUE.receive().await;
        let value = match r.op {
            0..=29 => match storage.as_mut() {
                Some(c) => r.file(c).await.unwrap_or(ERROR),
                None => ERROR,
            },
            32 => x3 as u64,
            33 => match &mut battery {
                Battery::Gauge(gauge) => gauge.percent().await,
                Battery::Divider { pin, .. } => {
                    if let Some(pin) = pin {
                        pad.lock()
                            .await
                            .adc
                            .read_oneshot(pin)
                            .await
                            .ok()
                            .map(crust_drivers::power::divider_percent)
                    } else {
                        None
                    }
                }
            }
            .map_or(ERROR, u64::from),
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
            35..=38 => r.settings(&mut settings),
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
            60 => battery.usb().await as u64,
            61 => (boot.cause == Wake::Power) as u64,
            62 if boot.start(r.slot != 0, r.arg != 0) != Start::Park => {
                (boot.start(r.slot != 0, r.arg != 0) == Start::Retain) as u64
            }
            62 | 64 => {
                if let Some(card) = storage.take()
                    && card.shutdown().await.is_err()
                {
                    esp_println::println!("SD shutdown failed, continuing to sleep");
                }
                esp_println::println!("[{}] [DBG] [MAIN] Entering deep sleep", super::millis());
                power::park(
                    b.lpwr,
                    &mut b.sd_power,
                    &mut b.panel.reset,
                    &mut pad.lock().await.button,
                )
                .await
            }
            40.. => b.panel.operation(r, &mut *bus.lock().await).await,
            _ => ERROR,
        };
        let gate = GATE.try_get().unwrap();
        critical_section::with(|cs| gate.result.borrow(cs).set(value));
        gate.ready.give();
    }
}

type Nvs<'a> = crust_flash::Settings<esp_bootloader_esp_idf::partitions::FlashRegion<'a, 'static>>;
fn nvs<'a>(flash: &'a mut esp_hal::flash::Flash<'static, esp_hal::Blocking>) -> Option<Nvs<'a>> {
    use esp_bootloader_esp_idf::partitions::{
        DataPartitionSubType, PARTITION_TABLE_MAX_LEN, PartitionType, read_partition_table,
    };
    let mut buf = [0; PARTITION_TABLE_MAX_LEN];
    let table = read_partition_table(flash, &mut buf).ok()?;
    let entry = table
        .find_partition(PartitionType::Data(DataPartitionSubType::Nvs))
        .ok()??;
    let size = if cfg!(feature = "picco") {
        0xc000
    } else {
        0x5000
    };
    if (entry.offset(), entry.len()) != (0x9000, size) {
        return None;
    }
    Some(crust_flash::Settings(entry.as_flash_region(flash).ok()?))
}

#[cfg(feature = "esp32c3")]
fn select_board(nvs: &mut Nvs<'_>, detected: Option<sensors::Board>) -> bool {
    let forced = nvs.device_override().ok().flatten();
    let cached = nvs.detected_device().ok().flatten();
    match forced {
        Some(1) => false,
        Some(2) => true,
        _ => match detected {
            None => cached == Some(2),
            Some(board) => {
                let code = if board == sensors::Board::X3 { 2 } else { 1 };
                if cached != Some(code) && nvs.cache_device(code).is_err() {
                    esp_println::println!("Board cache unavailable");
                }
                code == 2
            }
        },
    }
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
extern "C" fn board_clock_floor(raise: i64) -> i64 {
    call(38, 0, 0, 0, raise as u64) as i64
}
