//! One task owns every Wi-Fi incarnation. Guest calls cross a synchronous
//! rendezvous. No stack handle, driver, socket, or borrowed buffer escapes.
extern crate alloc;
use alloc::vec::Vec;
use core::{
    ffi::{CStr, c_char},
    fmt::Write,
};
use crust_board::{
    c3::RADIO,
    radio::{Link, Mode, Network, WIFI_DEMAND},
};
use embassy_futures::select::{Either, Either3, select, select3};
use embassy_net::{Stack, StackResources, StaticConfigV4};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, once_lock::OnceLock, signal::Signal,
};
use embassy_time::{Duration, with_timeout};
use esp_radio::wifi::{
    AuthenticationMethod, AuthenticationMethodConfig, Config, ConnectionError, ControllerConfig,
    DisconnectReason, Interface, PowerSaveMode, WifiController, WifiError,
    ap::AccessPointConfig,
    scan::{AccessPointInfo, ScanConfig},
    sta::{ScanMethod, StationConfig},
};
use esp_radio_rtos_driver::semaphore::{SemaphoreHandle as Sem, SemaphoreKind};
use esp_sync::NonReentrantMutex as Mutex;

use super::{services, sync};
mod socket;
mod time_service;
pub(crate) use socket::Tcp;

enum Request {
    Station,
    AccessPoint(AccessPointConfig, StaticConfigV4),
    Disconnect,
    Off,
    Scan,
    Join(StationConfig),
    Power(PowerSaveMode),
    Rssi,
    Name(usize),
    Socket(socket::Operation),
}

use crust_board::http::{Error, Result};
fn error(e: WifiError) -> Error {
    if matches!(e, WifiError::OutOfMemory) {
        Error::Memory
    } else {
        Error::Network
    }
}
struct Rendezvous {
    owner: Sem,
    done: Sem,
    result: Mutex<Result<usize>>,
}
static GATE: OnceLock<Rendezvous> = OnceLock::new();
static COMMAND: Signal<CriticalSectionRawMutex, Request> = Signal::new();
static STATE: Mutex<Network> = Mutex::new(Network::OFF);

fn gate() -> &'static Rendezvous {
    GATE.get_or_init(|| Rendezvous {
        owner: Sem::new(SemaphoreKind::Mutex),
        done: sync::binary(),
        result: Mutex::new(Ok(0)),
    })
}

// Only guest threads wait for a reply. The Embassy executor never blocks.
fn call(command: Request) -> Result<usize> {
    let g = gate();
    assert!(g.owner.take(None));
    COMMAND.signal(command);
    assert!(g.done.take(None));
    let result = g.result.with(|r| *r);
    g.owner.give();
    result
}
fn reply(value: Result<usize>) {
    if value == Err(Error::Memory) {
        services::memory_error();
    }
    gate().result.with(|r| *r = value);
    gate().done.give();
}

pub(crate) fn network() -> Network {
    STATE.with(|s| *s)
}

// A relay can be writing back to the browser while the outbound worker
// owns a TCP connection. Use the same exclusion as client calls, but a
// separate signal so the server remains reachable during that exchange.
pub(crate) fn server_call(start: impl FnOnce()) -> i32 {
    let g = gate();
    assert!(g.owner.take(None));
    let value = if network().mode.is_some() {
        start();
        assert!(g.done.take(None));
        g.result.with(|r| r.map_or(-1, |n| n as i32))
    } else {
        -1
    };
    g.owner.give();
    value
}

pub(crate) fn server_reply(value: i32) {
    reply(Ok(value as usize));
}

pub(crate) fn rssi() -> i32 {
    call(Request::Rssi).map_or(0, |n| n as i32)
}

pub(crate) fn station_name(out: &mut [u8; 33]) {
    out.fill(0);
    let _ = call(Request::Name(out.as_mut_ptr().expose_provenance()));
}

/// NETS calls this from a synchronous guest thread. The AP address and
/// credentials are selected by the application, never by the radio driver.
pub(crate) fn access_point(config: AccessPointConfig, net: StaticConfigV4) -> Result<()> {
    call(Request::AccessPoint(config, net)).map(|_| ())
}

#[embassy_executor::task]
pub(super) async fn serve() {
    let ports = RADIO.get().await;
    let mut request = COMMAND.wait().await;
    loop {
        let (mode, controller, net) = match request {
            Request::Station => (
                Mode::Station,
                ControllerConfig::default(),
                embassy_net::Config::default(),
            ),
            Request::AccessPoint(config, net) => (
                Mode::AccessPoint,
                ControllerConfig::default().with_initial_config(Config::AccessPoint(config)),
                embassy_net::Config::ipv4_static(net),
            ),
            Request::Disconnect | Request::Off => {
                reply(Ok(0));
                request = COMMAND.wait().await;
                continue;
            }
            _ => {
                reply(Err(Error::Closed));
                request = COMMAND.wait().await;
                continue;
            }
        };
        WIFI_DEMAND.set(true);
        let result = {
            let mut lease = ports.wifi().await;
            run(lease.reborrow(), mode, controller, net).await
        };
        STATE.with(|s| *s = Network::OFF);
        WIFI_DEMAND.set(false);
        match result {
            Ok(Request::Off) => {
                reply(Ok(0));
                request = COMMAND.wait().await;
            }
            Ok(next) => request = next,
            Err(e) => {
                reply(Err(e));
                request = COMMAND.wait().await;
            }
        }
    }
}

async fn run(
    device: esp_hal::peripherals::WIFI<'_>,
    mode: Mode,
    controller: ControllerConfig,
    config: embassy_net::Config,
) -> Result<Request> {
    // A DHCP lease and the resolver keep two slots. Time sync can overlap
    // an outbound fetch or relay while the server owns all its listeners.
    const SOCKETS: usize = 2 + 1 + 1 + services::server::SOCKETS;
    let mut resources = Vec::new();
    resources.try_reserve_exact(1).map_err(|_| Error::Memory)?;
    resources.push(StackResources::<SOCKETS>::new());
    let mut wifi = WifiController::new(device, controller).map_err(error)?;
    let driver = match mode {
        Mode::Station => Interface::station(),
        Mode::AccessPoint => Interface::access_point(),
    };
    let seed = (u64::from(super::board_random()) << 32) | u64::from(super::board_random());
    let (stack, mut runner) = embassy_net::new(driver, config, &mut resources[0], seed);
    STATE.with(|s| {
        *s = Network {
            mode: Some(mode),
            address: address(stack),
            ..Network::OFF
        }
    });
    reply(Ok(0));
    let next = match select3(
        runner.run(),
        select(
            services::server::serve(stack, mode),
            time_service::run(stack),
        ),
        commands(&mut wifi, stack, mode),
    )
    .await
    {
        Either3::Third(r) => r,
        _ => unreachable!("runner and listeners must run until cancelled"),
    };
    time_service::stop();
    drop(runner);
    if wifi.is_connected() {
        let _ = with_timeout(Duration::from_secs(2), wifi.disconnect_async()).await;
    }
    Ok(next)
}
fn address(stack: Stack<'_>) -> [u8; 4] {
    stack
        .config_v4()
        .map_or([0; 4], |v| v.address.address().octets())
}

async fn commands(wifi: &mut WifiController<'_>, stack: Stack<'_>, mode: Mode) -> Request {
    let mut next = None;
    loop {
        let r = if let Some(r) = next.take() {
            r
        } else if network().status() == Link::Online {
            match select(COMMAND.wait(), stack.wait_config_down()).await {
                Either::First(r) => r,
                Either::Second(()) => {
                    disconnected();
                    continue;
                }
            }
        } else {
            COMMAND.wait().await
        };
        match r {
            Request::Station if mode == Mode::Station => reply(Ok(0)),
            Request::Off | Request::AccessPoint(..) | Request::Station => return r,
            Request::Disconnect => {
                if wifi.is_connected() {
                    let _ = with_timeout(Duration::from_secs(2), wifi.disconnect_async()).await;
                }
                disconnected();
                reply(Ok(0));
            }
            Request::Power(ps) => reply(wifi.set_power_saving(ps).map(|_| 0).map_err(error)),
            Request::Rssi => reply(wifi.rssi().map(|n| n as usize).map_err(error)),
            Request::Name(out) => {
                reply(
                    wifi.ap_info()
                        .map(|info| {
                            let name = info.ssid.as_bytes();
                            let dst = core::ptr::with_exposed_provenance_mut(out);
                            // SAFETY: station_name lends 33 bytes until reply. A station SSID fits 32.
                            unsafe {
                                core::ptr::copy_nonoverlapping(name.as_ptr(), dst, name.len())
                            };
                            name.len()
                        })
                        .map_err(error),
                );
            }
            Request::Scan => {
                SCAN.with(|s| *s = Scan::Pending);
                reply(Ok(0));
                let found = with_timeout(
                    Duration::from_secs(15),
                    wifi.scan_async(&ScanConfig::default()),
                )
                .await;
                let done = match found {
                    Ok(Ok(rows)) => {
                        #[cfg(feature = "ui_oracle")]
                        let rows = oracle_scan(rows);
                        Scan::Ready(rows)
                    }
                    Ok(Err(WifiError::OutOfMemory)) => {
                        services::memory_error();
                        Scan::Failed
                    }
                    _ => Scan::Failed,
                };
                SCAN.with(|s| {
                    if matches!(s, Scan::Pending) {
                        *s = done
                    }
                });
            }
            Request::Join(sta) => {
                STATE.with(|s| {
                    s.address = [0; 4];
                    s.link = Link::Starting;
                });
                reply(Ok(0));
                let start = embassy_time::Instant::now();
                let result = join(wifi, stack, sta).await;
                if result == Link::Online {
                    esp_println::println!(
                        "Wi-Fi lease us={} free={}",
                        start.elapsed().as_micros(),
                        esp_alloc::HEAP.free()
                    );
                }
                STATE.with(|s| {
                    s.link = result;
                    s.address = address(stack);
                });
            }
            Request::Socket(op) => next = socket::handle(stack, op).await,
        }
    }
}

fn disconnected() {
    STATE.with(|s| {
        s.link = Link::Disconnected;
        s.address = [0; 4]
    });
}
// The first DHCPDISCOVER must go out on an associated interface.
// smoltcp's default retry is ten seconds, the entire saved-join budget.
async fn configure_station(stack: Stack<'_>) {
    // The runner is polled first in select3. Neither an association event
    // arriving after that poll nor set_config_v4 guarantees another wake.
    // Bound the wait for the first poll with a station address pending.
    while !stack.is_link_up() {
        embassy_time::Timer::after_millis(20).await;
    }
    let mut dhcp = embassy_net::DhcpConfig::default();
    dhcp.retry_config.discover_timeout = core::time::Duration::from_secs(1).into();
    dhcp.retry_config.initial_request_timeout = core::time::Duration::from_secs(1).into();
    dhcp.hostname = "CrossPoint-Reader-".try_into().ok();
    if let Some(name) = dhcp.hostname.as_mut() {
        for octet in esp_hal::efuse::base_mac_address().as_bytes() {
            let _ = write!(name, "{octet:02X}");
        }
    }
    stack.set_config_v4(embassy_net::ConfigV4::Dhcp(dhcp));
    embassy_futures::yield_now().await;
    stack.wait_config_up().await;
}

async fn join(wifi: &mut WifiController<'_>, stack: Stack<'_>, sta: StationConfig) -> Link {
    let start = embassy_time::Instant::now();
    stack.set_config_v4(embassy_net::ConfigV4::None);
    if let Err(e) = wifi.set_config(&Config::Station(sta)) {
        if error(e) == Error::Memory {
            services::memory_error();
        }
        esp_println::println!("NETC configuration rejected");
        return Link::Failed;
    }
    match with_timeout(Duration::from_secs(10), wifi.connect_async()).await {
        Ok(Ok(_)) => esp_println::println!("NETC associated us={}", start.elapsed().as_micros()),
        Ok(Err(ConnectionError::Failed(info))) => {
            esp_println::println!(
                "NETC join failed reason={:?} us={}",
                info.reason,
                start.elapsed().as_micros()
            );
            return if matches!(info.reason, DisconnectReason::NoAccessPointFound) {
                Link::Missing
            } else {
                Link::Failed
            };
        }
        Ok(Err(_)) => {
            esp_println::println!("NETC controller error");
            return Link::Failed;
        }
        Err(_) => {
            esp_println::println!("NETC association timeout");
            return Link::Failed;
        }
    }
    if with_timeout(Duration::from_secs(10), configure_station(stack))
        .await
        .is_ok()
    {
        Link::Online
    } else {
        esp_println::println!("NETC DHCP timeout link={}", stack.is_link_up());
        Link::Failed
    }
}

// The emulator adds random jitter to every reported signal. The reference
// harness restores the three nominal values here before the UI sorts them.
// Only the test image has this breakpoint. The fixture never changes order,
// names, authentication or which rows the driver returned.
#[cfg(feature = "ui_oracle")]
fn oracle_scan(mut rows: Vec<AccessPointInfo>) -> Vec<AccessPointInfo> {
    for row in &mut rows {
        let name = row.ssid.as_bytes();
        board_scan_sample(name.as_ptr(), name.len(), &mut row.signal_strength);
    }
    rows
}
#[cfg(feature = "ui_oracle")]
#[inline(never)]
#[unsafe(no_mangle)]
extern "C" fn board_scan_sample(name: *const u8, len: usize, signal: &mut i8) {
    core::hint::black_box((name, len, signal));
}

enum Scan {
    Pending,
    Failed,
    Ready(Vec<AccessPointInfo>),
}
static SCAN: Mutex<Scan> = Mutex::new(Scan::Failed);

#[unsafe(no_mangle)]
pub(crate) extern "C" fn board_station() -> bool {
    call(Request::Station).is_ok()
}
#[unsafe(no_mangle)]
extern "C" fn board_scan_begin() {
    if call(Request::Scan).is_err() {
        SCAN.with(|s| *s = Scan::Failed);
    }
}
#[unsafe(no_mangle)]
extern "C" fn board_scan_complete() -> i32 {
    SCAN.with(|s| match s {
        Scan::Pending => -1,
        Scan::Failed => -2,
        Scan::Ready(v) => v.len() as i32,
    })
}
#[unsafe(no_mangle)]
extern "C" fn board_scan_delete() {
    SCAN.with(|s| *s = Scan::Failed);
}

fn row<T: Default>(index: u32, read: impl FnOnce(&AccessPointInfo) -> T) -> T {
    SCAN.with(|s| match s {
        Scan::Ready(v) => v.get(index as usize).map(read).unwrap_or_default(),
        _ => T::default(),
    })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_scan_name(index: u32, out: *mut u8) {
    let name = row(index, |ap| ap.ssid);
    let bytes = name.as_bytes();
    // SAFETY: the Wi-Fi leaf lends 33 writable bytes, SSIDs are at most 32.
    unsafe { out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    // SAFETY: the spare byte belongs to the same output.
    unsafe { out.add(bytes.len()).write(0) };
}
#[unsafe(no_mangle)]
extern "C" fn board_scan_rssi(index: u32) -> i32 {
    row(index, |ap| i32::from(ap.signal_strength))
}
#[unsafe(no_mangle)]
extern "C" fn board_scan_encrypted(index: u32) -> u8 {
    row(index, |ap| {
        u8::from(ap.auth_method != Some(AuthenticationMethod::None))
    })
}

fn station(name: &[u8], key: &[u8]) -> Option<StationConfig> {
    if name.is_empty() {
        return None;
    }
    let auth = if key.is_empty() {
        AuthenticationMethodConfig::Open
    } else {
        AuthenticationMethodConfig::Wpa2Personal(key.try_into().ok()?)
    };
    Some(
        StationConfig::default()
            .with_ssid(name.try_into().ok()?)
            .with_authentication(auth)
            .with_scan_method(ScanMethod::AllChannels),
    )
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_join(name: *const c_char, key: *const c_char, auth: u8) {
    // SAFETY: the app lends the terminated SSID for this call.
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    let key = if auth != 0 && !key.is_null() {
        // SAFETY: a protected join loans the terminated credential until return.
        unsafe { CStr::from_ptr(key) }.to_bytes()
    } else {
        &[]
    };
    // The product leaves the station disconnected if a WPA passphrase
    // cannot form a station configuration. The application then displays
    // its own timed failure (wifi-t2), even when no such AP was found.
    if !key.is_empty() && key.len() < 8 {
        disconnected();
        return;
    }
    if !station(name, key).is_some_and(|sta| call(Request::Join(sta)).is_ok()) {
        STATE.with(|s| s.link = Link::Failed);
    }
}
#[unsafe(no_mangle)]
pub(crate) extern "C" fn board_connected() -> bool {
    network().status() == Link::Online
}
#[unsafe(no_mangle)]
extern "C" fn board_has_address() -> bool {
    network().address != [0; 4]
}
#[unsafe(no_mangle)]
extern "C" fn board_wifi_active() -> bool {
    network().mode.is_some()
}
#[unsafe(no_mangle)]
pub(crate) extern "C" fn xp_web_address(ap: bool) -> u32 {
    network().address(ap)
}
#[unsafe(no_mangle)]
pub(crate) extern "C" fn xp_net_status() -> i32 {
    network().status() as i32
}
#[unsafe(no_mangle)]
pub(crate) extern "C" fn board_disconnect(off: bool) {
    let _ = call(if off {
        Request::Off
    } else {
        Request::Disconnect
    });
}
#[unsafe(no_mangle)]
pub(crate) extern "C" fn board_wifi_awake() {
    let _ = call(Request::Power(PowerSaveMode::None));
}
