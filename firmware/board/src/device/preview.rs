// Keep the installed descriptor contract, including the maximum eFuse
// block revision (1.99). The builder supplies a reproducible timestamp.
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

#[cfg(feature = "drive")]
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
    if hardware::drive_active() {
        return;
    }
    esp_println::Printer::write_bytes(bytes);
}
// Xtensa saves the return address in the guest's abort trampoline.
#[cfg(target_arch = "xtensa")]
#[unsafe(export_name = "abort_at")]
extern "C" fn xtensa_abort(caller: usize) -> ! {
    #[cfg(feature = "drive")]
    if hardware::drive_active() {
        protection::remember(crust_drivers::restart::Record {
            cause: crust_drivers::restart::Cause::Abort,
            location: caller as u32,
            line: 0,
        });
        board_restart();
    }
    abort_at(caller)
}

#[cfg(feature = "drive")]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    let (file, line) = info.location().map_or(("", 0), |at| (at.file(), at.line()));
    protection::remember(crust_drivers::restart::Record::panic(file, line));
    if hardware::drive_active() {
        board_restart();
    }
    if let Some(location) = info.location() {
        esp_println::println!("Crust panic at {}:{}", location.file(), location.line());
    }
    board_restart()
}
