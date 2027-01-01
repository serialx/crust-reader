//! The C3's two clients share SPI2. A single Embassy task owns the bus,
//! pins and open files. Reply before the calling thread releases its borrow.
#[cfg(feature = "esp32c3")]
use crate::device::font;
#[cfg(feature = "esp32c3")]
use crate::device::power::{Battery, Contacts};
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
    gpio::Flex,
    i2c::master::{Config as I2cConfig, I2c},
    peripherals::{GPIO0, GPIO1, GPIO2, GPIO7, GPIO8, GPIO10, GPIO20, I2C0, SPI2},
};
use esp_radio_rtos_driver::semaphore::{SemaphoreHandle as Sem, SemaphoreKind};
#[cfg(feature = "drive")]
pub use preview::drive_active;
#[cfg(feature = "buffered")]
pub use preview::{prepare, serve};

#[cfg(feature = "esp32c3")]
struct Socket {
    peripheral: SPI2<'static>,
    clock: GPIO8<'static>,
    data: GPIO10<'static>,
    miso: GPIO7<'static>,
}
#[cfg(feature = "esp32c3")]
impl Socket {
    fn start(self) -> Spi<'static, Async> {
        Spi::new(
            self.peripheral,
            Config::default().with_frequency(Rate::from_khz(400)),
        )
        .unwrap()
        .with_sck(self.clock)
        .with_miso(self.miso)
        .with_mosi(self.data)
        .into_async()
    }
}

#[cfg(feature = "esp32c3")]
struct Probe<'a> {
    dc: &'a mut Output<'static>,
    data: Flex<'a>,
    clock: Output<'a>,
}
#[cfg(feature = "esp32c3")]
impl crust_drivers::panel::VersionBus for Probe<'_> {
    fn clock(&mut self, high: bool) {
        self.clock.set_level(Level::from(high));
    }
    fn data(&mut self, high: bool) {
        self.data.set_level(Level::from(high));
    }
    fn command(&mut self, active: bool) {
        self.dc.set_level(Level::from(!active));
    }
    fn read(&self) -> bool {
        self.data.is_high()
    }
    fn release(&mut self) {
        self.data.set_output_enable(false);
        self.data.set_input_enable(true);
    }
}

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
    #[cfg_attr(feature = "device_control", allow(dead_code))]
    sd_power: Output<'static>,
    sd_cs: Output<'static>,
    panel: Panel,
    spi: Socket,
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
pub fn prepare(p: Peripherals) -> (Board, TIMG0<'static>) {
    updates::bind(esp_hal::flash::Flash::new(p.FLASH, Default::default()).unwrap());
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
    let spi = Socket {
        peripheral: p.SPI2,
        clock: p.GPIO8,
        miso: p.GPIO7,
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
#[unsafe(no_mangle)]
extern "C" fn board_model() -> u8 {
    call(32, 0, 0, 0, 0) as u8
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
    #[cfg(feature = "esp32c3")]
    async fn probe(&mut self, pins: &mut Socket) -> bool {
        let mut probe = Probe {
            dc: &mut self.dc,
            data: Flex::new(pins.data.reborrow()),
            clock: Output::new(pins.clock.reborrow(), Level::Low, OutputConfig::default()),
        };
        probe.data.set_output_enable(true);
        self.reset.set_high();
        Timer::after_millis(10).await;
        self.reset.set_low();
        Timer::after_millis(50).await;
        self.reset.set_high();
        Timer::after_millis(50).await;
        let _ = with_timeout(Duration::from_millis(300), self.busy.wait_for_high()).await;
        self.cs.set_low();
        let alternate = crust_drivers::panel::uc8279(&mut probe, esp_hal::delay::Delay::new());
        self.cs.set_high();
        alternate
    }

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
        scanned: sync::binary(),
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
    let mut slots = crust_drivers::font::Slots::default();
    let identified = updates::settings(|s| select_board(s, detect)).and_then(Result::ok);
    let x3 = identified.unwrap_or(detect == Some(sensors::Board::X3));
    let stored = updates::settings(|s| s.clock_floor()).and_then(Result::ok);
    let settings_ready = identified.is_some() && stored.is_some();
    let mut floor = crust_board::clock_floor::ClockFloor::new(stored.flatten().unwrap_or(0));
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
    }
    static PAD: static_cell::StaticCell<Pad> = static_cell::StaticCell::new();
    let pad: &'static Pad = PAD.init(Mutex::new(contacts));
    spawner.spawn(scan_keys(pad, keys).unwrap());
    spawner.spawn(super::console::receive(b.usb).unwrap());
    let mut imu = None;
    let mut capacity = crust_drivers::capacity::Capacity::default();
    let alternate = x3 && b.panel.probe(&mut b.spi).await;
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
            32 => u64::from(x3) + u64::from(alternate),
            33 => battery
                .percent(&mut pad.lock().await.adc)
                .await
                .map_or(ERROR, u64::from),
            34 if x3 && r.slot == 1 => {
                // SAFETY: board_set_calendar lends this initialized value until reply.
                let date = unsafe { *(r.ptr as *const Calendar) };
                let Battery::Gauge(gauge) = &mut battery else {
                    unreachable!()
                };
                gauge.set_calendar(date, r.arg as u8).await as u64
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
fn select_board(
    nvs: &mut updates::Nvs<'_>,
    detected: Option<sensors::Board>,
) -> Result<bool, crust_flash::Error> {
    let forced = nvs.device_override()?;
    let cached = nvs.detected_device()?;
    Ok(match forced {
        Some(1) => false,
        Some(2) => true,
        _ => match detected {
            None => cached == Some(2),
            Some(board) => {
                let code = if board == sensors::Board::X3 { 2 } else { 1 };
                if !cfg!(feature = "client_probe")
                    && cached != Some(code)
                    && nvs.cache_device(code).is_err()
                {
                    esp_println::println!("Board cache unavailable");
                }
                code == 2
            }
        },
    })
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
