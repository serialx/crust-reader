mod bluetooth;
#[cfg(feature = "client_probe")]
mod client_probe;
mod codec;
mod console;
#[cfg(feature = "esp32c3")]
mod font;
mod hardware;
mod heap;
#[cfg(any(
    feature = "ui_oracle",
    feature = "device_control",
    feature = "client_probe"
))]
mod marks;
#[cfg(feature = "esp32c3")]
mod power;
#[cfg(feature = "power-trace")]
mod power_trace;
#[cfg(feature = "esp32c3")]
mod probe;
mod protection;
mod radio;
mod services;
mod sync;
mod wall;

use core::sync::atomic::{AtomicBool, Ordering};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use esp_hal::{
    clock::CpuClock,
    time::{Duration, Instant},
    timer::timg::TimerGroup,
};
use esp_rtos::{
    CurrentThreadHandle,
    embassy::Executor,
    thread::{Stack, ThreadSpawner},
};
use static_cell::{ConstStaticCell, StaticCell};

use esp_bootloader_esp_idf as bootloader;
#[cfg(feature = "esp32c3")]
bootloader::esp_app_desc!(
    match option_env!("CRUST_BUILD_VERSION") {
        Some(version) => version,
        None => env!("CARGO_PKG_VERSION"),
    },
    env!("CARGO_PKG_NAME"),
    bootloader::BUILD_TIME,
    bootloader::BUILD_DATE,
    bootloader::ESP_IDF_COMPATIBLE_VERSION,
    bootloader::MMU_PAGE_SIZE,
    0,
    u16::MAX,
    bootloader::SECURE_VERSION
);

// Keep the installed descriptor contract, including the maximum eFuse
// block revision (1.99). The builder supplies a reproducible timestamp.
#[cfg(feature = "buffered")]
esp_bootloader_esp_idf::esp_app_desc!(
    "2.1.0-crust.11",
    if cfg!(feature = "drive") {
        "arduino-lib-builder"
    } else {
        "crust-reader"
    },
    esp_bootloader_esp_idf::BUILD_TIME,
    esp_bootloader_esp_idf::BUILD_DATE,
    esp_bootloader_esp_idf::ESP_IDF_COMPATIBLE_VERSION,
    esp_bootloader_esp_idf::MMU_PAGE_SIZE,
    0,
    199,
    esp_bootloader_esp_idf::SECURE_VERSION
);

unsafe extern "C" {
    static __init_array_start: u8;
    static __init_array_end: u8;
    fn guest_bind(mounted: bool);
    fn guest_launch(mounted: bool, crash: bool);
    fn guest_frame();
    fn guest_render() -> bool;
}

static PAINT: Signal<CriticalSectionRawMutex, ()> = Signal::new();

#[esp_hal::main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    heap::init();
    #[cfg(any(
        feature = "ui_oracle",
        feature = "device_control",
        feature = "client_probe"
    ))]
    {
        unsafe extern "C" {
            static _stack_end: u8;
        }
        // SAFETY: runtime.x places _stack_end at the base of this executor stack.
        unsafe { marks::IO.start((&raw const _stack_end).addr()) };
    }
    #[cfg(feature = "esp32c3")]
    esp_println::println!(
        "Crust C3 ABI {} CROSSPOINT-BOARD-V1:x4;",
        crust_board::xp_abi_version()
    );
    #[cfg(feature = "buffered")]
    esp_println::println!(
        "Crust ABI {} {}",
        crust_board::xp_abi_version(),
        services::updates::BOARD_TAG
    );
    let (io, timer) = hardware::prepare(peripherals);
    #[cfg(not(feature = "power-trace"))]
    esp_rtos::start(TimerGroup::new(timer).timer0);
    #[cfg(feature = "power-trace")]
    esp_rtos::start_with_idle_hook(TimerGroup::new(timer).timer0, power_trace::idle);
    CurrentThreadHandle::get().set_priority(2);
    sync::init();
    static EXECUTOR: StaticCell<Executor> = StaticCell::new();
    EXECUTOR.init_with(Executor::new).run(|spawner| {
        if cfg!(feature = "ble_scan") {
            #[cfg(feature = "ble_scan")]
            spawner.spawn(bluetooth::probe::scan().unwrap());
            return;
        }
        spawner.spawn(radio::serve().unwrap());
        spawner.spawn(services::release::writer().unwrap());
        spawner.spawn(hardware::serve(io, spawner).unwrap());
    })
}

// The application ABI is synchronous. Give each of its two independent
// call stacks a thread, so a borrowed buffer can outlive an awaited transfer.
fn start_guest(mounted: bool) {
    #[cfg(feature = "buffered")]
    static APP: ConstStaticCell<Stack<24576>> = ConstStaticCell::new(Stack::new());
    #[cfg(feature = "esp32c3")]
    static APP: ConstStaticCell<Stack<16384>> = ConstStaticCell::new(Stack::new());
    let stack = APP.take();
    #[cfg(any(
        feature = "ui_oracle",
        feature = "device_control",
        feature = "client_probe"
    ))]
    let bottom = core::ptr::from_mut(stack).addr();
    ThreadSpawner::from_static(stack)
        .with_name("application")
        .with_priority(1)
        .spawn(move || {
            #[cfg(any(
                feature = "ui_oracle",
                feature = "device_control",
                feature = "client_probe"
            ))]
            // SAFETY: bottom is the address of the Stack passed to this spawner.
            unsafe {
                marks::APP.start(bottom)
            };
            #[cfg(feature = "power-trace")]
            let entry = 0;
            #[cfg(feature = "power-trace")]
            power_trace::start(0, &entry);
            constructors();
            // As on the product, the serial port opens after static initialization.
            SERIAL_OPEN.store(true, Ordering::Release);
            esp_println::println!("Guest initialized");
            #[cfg(feature = "client_probe")]
            if cfg!(feature = "client_probe") {
                client_probe::run(mounted);
            }
            // SAFETY: C++ objects are initialized and this thread owns app startup.
            unsafe { guest_bind(mounted) };
            esp_println::println!("Application bound");
            start_render();
            let crash = protection::crust_boot_crash();
            // SAFETY: the table is bound and the render executor is running.
            unsafe { guest_launch(mounted, crash) };
            #[cfg(feature = "power-trace")]
            let mut start = 0;
            let mut first = mounted && !crash;
            loop {
                #[cfg(feature = "power-trace")]
                power_trace::frame(&mut start);
                // SAFETY: only this thread enters the shared application loop.
                unsafe { guest_frame() };
                if first {
                    hardware::confirm_start();
                    first = false;
                }
                #[cfg(feature = "ui_oracle")]
                protection::exercise();
                protection::frame_completed();
            }
        })
        .detach();
}

// ESP-IDF startup.c:101-108 visits Xtensa GCC's .ctors in reverse.
#[cfg(feature = "esp32s3")]
fn constructors() {
    let mut end = (&raw const __init_array_end).cast::<unsafe extern "C" fn()>();
    while end.addr() > (&raw const __init_array_start).addr() {
        end = end.wrapping_sub(1);
        // SAFETY: the script retains aligned function pointers and omits CRT sentinels.
        let run = unsafe { end.read() };
        // SAFETY: each global constructor runs once before the guest starts.
        unsafe { run() };
    }
}

#[cfg(not(feature = "esp32s3"))]
fn constructors() {
    let mut init = (&raw const __init_array_start).cast::<unsafe extern "C" fn()>();
    while init.addr() < (&raw const __init_array_end).addr() {
        // SAFETY: runtime.x retains only aligned constructor pointers here.
        let run = unsafe { init.read() };
        // SAFETY: one call per constructor in link order before guest startup.
        unsafe { run() };
        init = init.wrapping_add(1);
    }
}

fn start_render() {
    static RENDER: ConstStaticCell<Stack<12288>> = ConstStaticCell::new(Stack::new());
    static EXECUTOR: StaticCell<Executor> = StaticCell::new();
    let stack = RENDER.take();
    #[cfg(any(
        feature = "ui_oracle",
        feature = "device_control",
        feature = "client_probe"
    ))]
    let bottom = core::ptr::from_mut(stack).addr();
    ThreadSpawner::from_static(stack)
        .with_name("render")
        // Let the application publish the rest of a transition before
        // taking its paint signal. A synchronous request, I/O or the next
        // input wait blocks that thread and lets this executor run.
        .with_priority(0)
        .spawn(move || {
            #[cfg(any(
                feature = "ui_oracle",
                feature = "device_control",
                feature = "client_probe"
            ))]
            // SAFETY: bottom is the address of the Stack passed to this spawner.
            unsafe {
                marks::RENDER.start(bottom)
            };
            #[cfg(feature = "power-trace")]
            let entry = 0;
            #[cfg(feature = "power-trace")]
            power_trace::start(1, &entry);
            EXECUTOR
                .init_with(Executor::new)
                .run(|spawner| spawner.spawn(render().unwrap()))
        })
        .detach();
}

#[embassy_executor::task]
async fn render() {
    loop {
        PAINT.wait().await;
        let Some(ticket) = sync::begin() else {
            continue;
        };
        protection::painting(true);
        loop {
            // UITheme sets its pending flag before taking the scene lock,
            // then clears it before releasing that lock. Arm before the
            // test so even an unlock during the call is observed.
            sync::SCENE_RELEASED.reset();
            // SAFETY: exclusive render entry. The adapter takes the application
            // render lock before borrowing a scene or drawing anything.
            if unsafe { guest_render() } {
                break;
            }
            sync::SCENE_RELEASED.wait().await;
        }
        sync::complete(ticket);
        protection::painting(false);
        heap::log();
        #[cfg(any(
            feature = "ui_oracle",
            feature = "device_control",
            feature = "client_probe"
        ))]
        marks::log();
    }
}

#[unsafe(no_mangle)]
extern "C" fn esp_timer_get_time() -> i64 {
    Instant::now().duration_since_epoch().as_micros() as i64
}
#[unsafe(no_mangle)]
extern "C" fn millis() -> u32 {
    (esp_timer_get_time() / 1000) as u32
}
#[unsafe(no_mangle)]
extern "C" fn board_millis() -> u32 {
    millis()
}
#[unsafe(no_mangle)]
extern "C" fn delay(ms: u32) {
    // Only crust_platform::delay_ms enters here. The 10 ms waits in
    // app/driver.rs and runtime_ports.rs poll the same contact sampler.
    // All timed guest operations use board_delay, including panel resets.
    if ms == 10 {
        hardware::next_sample();
    } else {
        board_delay(ms);
    }
}
#[unsafe(no_mangle)]
extern "C" fn board_delay(ms: u32) {
    #[cfg(feature = "power-trace")]
    power_trace::delay();
    CurrentThreadHandle::get().delay(Duration::from_millis(ms as u64));
}
#[unsafe(export_name = "yield")]
extern "C" fn yield_task() {
    // The update screens poll with yield instead of waiting for a key.
    // esp-rtos only rotates peers on yield. Block for one tick when the
    // lower-priority renderer has work or that paint can starve forever.
    if PAINT.signaled() && !board_is_render() {
        board_delay(1);
    } else {
        esp_radio_rtos_driver::yield_task()
    }
}
#[unsafe(no_mangle)]
extern "C" fn board_is_render() -> bool {
    CurrentThreadHandle::get().name() == Some("render")
}
static SERIAL_OPEN: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
unsafe extern "C" fn board_write(p: *const u8, len: usize) {
    if len == 0 || !SERIAL_OPEN.load(Ordering::Acquire) {
        return;
    }
    // A blocking serial transfer lets the product's peer task take a
    // pending notification. Our polled writer runs to completion instead.
    // Account for that handoff before the caller can post another batch.
    if PAINT.signaled() && !board_is_render() {
        sync::accept();
    }
    // SAFETY: the guest retains this readable span for the synchronous write.
    let bytes = unsafe { core::slice::from_raw_parts(p, len) };
    #[cfg(feature = "drive")]
    if hardware::drive_active() {
        return;
    }
    esp_println::Printer::write_bytes(bytes);
}
#[unsafe(no_mangle)]
extern "C" fn board_random() -> u32 {
    esp_hal::rng::Rng::new().random()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_fill_random(p: *mut u8, n: usize) {
    for i in 0..n {
        // SAFETY: caller provides n writable output bytes.
        unsafe { p.wrapping_add(i).write(board_random() as u8) };
    }
}
#[unsafe(no_mangle)]
extern "C" fn board_restart() -> ! {
    esp_hal::system::software_reset()
}
#[cfg(target_arch = "riscv32")]
#[unsafe(naked)]
#[unsafe(no_mangle)]
extern "C" fn abort() -> ! {
    core::arch::naked_asm!("mv a0, ra", "tail {report}", report = sym abort_at);
}
#[cfg_attr(target_arch = "xtensa", unsafe(no_mangle))]
extern "C" fn abort_at(caller: usize) -> ! {
    protection::remember(crust_drivers::restart::Record {
        cause: crust_drivers::restart::Cause::Abort,
        location: caller as u32,
        line: 0,
    });
    #[cfg(feature = "drive")]
    if hardware::drive_active() {
        board_restart();
    }
    esp_println::println!("Crust abort at {caller:08x}");
    board_restart()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    let (file, line) = info.location().map_or(("", 0), |at| (at.file(), at.line()));
    protection::remember(crust_drivers::restart::Record::panic(file, line));
    #[cfg(feature = "drive")]
    if hardware::drive_active() {
        board_restart();
    }
    if let Some(location) = info.location() {
        esp_println::println!("Crust panic at {}:{}", location.file(), location.line());
    }
    board_restart()
}
