//! Loop-owned web session. Model publication never spans a pump, SD access,
//! DNS operation, child transition or wait for the renderer.
use super::{
    abi, app, network_modes, resources::Text, settings, wifi, ActivityResult, App, ModelCell,
    Owner, Session, Transition,
};
use super::{alloc::boxed::Box, Services};
use crate::{settings::opds::device as servers, web::server::Server};
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    mem::{self, MaybeUninit},
    ptr,
};
use xp_ui::{
    model::{Input, BACK},
    network::{
        calibre,
        leave::{self, Inherited, Look},
        web,
    },
};
mod paint;

unsafe extern "C" {
    fn xp_web_ticks() -> u32;
    fn xp_web_watchdog();
    fn xp_web_yield();
    fn xp_web_radio_mode() -> u32;
    fn xp_web_station_connected() -> bool;
    fn xp_web_rssi() -> i32;
    fn xp_web_sta();
    fn xp_web_ap();
    fn xp_web_off();
    fn xp_web_ap_begin() -> bool;
    fn xp_web_ap_end();
    fn xp_web_ssid(ap: bool, out: *mut u8);
    fn xp_web_mdns_end();
    fn xp_web_mdns_start();
    fn xp_web_dns_start() -> *mut c_void;
    fn xp_web_dns_next(server: *mut c_void);
    fn xp_web_dns_stop(server: *mut c_void);
    // SAFETY: TransferRadio returns a compile-time USB capability.
    safe fn xp_web_usb_supported() -> bool;
    fn xp_prepare_join_network() -> bool;
    fn xp_web_font_released();
    #[cfg(not(crust_shipping))]
    fn xp_web_activity_log(message: *const core::ffi::c_char, value: u32);
}

#[derive(Clone, Copy)]
pub(super) struct Network {
    pub ssid: [u8; 33],
    pub ip: [u8; 16],
}
impl Default for Network {
    fn default() -> Self {
        Self {
            ssid: [0; 33],
            ip: [0; 16],
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Model {
    web: web::State,
    calibre: calibre::State,
    network: Network,
    running: bool,
}
#[derive(Default)]
struct Names {
    upload: Text,
    completed: Text,
}
struct Transport {
    server: Option<Box<Server>>,
    dns: *mut c_void,
    fonts_released: bool,
    back: Inherited,
}
struct Transfer {
    app: &'static App,
    calibre: bool,
    model: ModelCell<Model>,
    // Owned by loopTask only, even while a published frame is being painted.
    transport: UnsafeCell<Transport>,
    mutex: UnsafeCell<MaybeUninit<[usize; 8]>>,
    names: UnsafeCell<Names>,
    frame: UnsafeCell<paint::Frame>,
}
pub(super) fn create(calibre: bool, join: bool) -> Option<Owner> {
    let app = app()?;
    unsafe {
        Owner::session(|p: *mut Transfer| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).calibre).write(calibre);
            ModelCell::initialize(ptr::addr_of_mut!((*p).model), app.runtime, |m| {
                m.write(Model {
                    web: web::State {
                        start_in_join: join.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            });
            ptr::addr_of_mut!((*p).transport).write(UnsafeCell::new(Transport {
                server: None,
                dns: ptr::null_mut(),
                fonts_released: false,
                back: Inherited::default(),
            }));
            servers::xp_servers_init_visit(ptr::addr_of_mut!((*p).mutex).cast());
            ptr::addr_of_mut!((*p).names).write(UnsafeCell::new(Names::default()));
            paint::init(ptr::addr_of_mut!((*p).frame).cast());
        })
    }
}
impl Drop for Transfer {
    fn drop(&mut self) {
        unsafe { servers::xp_servers_destroy_visit(self.mutex.get().cast()) }
    }
}
struct Run<'a> {
    owner: &'a Transfer,
    io: &'a mut Transport,
    look: Look,
}
impl Transfer {
    fn names<R>(&self, f: impl FnOnce(&mut Names) -> R) -> R {
        struct Guard(*mut c_void);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe { servers::xp_servers_lock_visit(self.0.cast(), false) }
            }
        }
        let p = self.mutex.get().cast();
        unsafe { servers::xp_servers_lock_visit(p, true) };
        let _guard = Guard(p.cast());
        f(unsafe { &mut *self.names.get() })
    }
    #[inline(never)]
    fn run(&self, event: u8, value: u8, input: Input) {
        let mut effects = Run {
            owner: self,
            io: unsafe { &mut *self.transport.get() },
            look: Look::new(unsafe { xp_web_ticks() }),
        };
        if self.calibre {
            let mut state = self.model.with(|m| m.calibre);
            state.run(&mut effects, event, input, value != 0);
        } else {
            let mut state = self.model.with(|m| m.web);
            state.run(&mut effects, event, value);
        }
    }
    fn failure(&self) {
        let r = self.app.resources;
        unsafe {
            r.popup_draw(r.translate(xp_core::i18n::ids::STR_MEMORY_ERROR));
        }
    }
}
impl Session for Transfer {
    fn facts(&self) -> abi::LegacyFacts {
        let running = self.model.with(|m| u8::from(m.running));
        abi::LegacyFacts {
            kind: if self.calibre { 0 } else { abi::FILE_TRANSFER },
            prevent_sleep: running,
            skip_delay: running,
            reader: 0,
            remote_input: 0,
            exclusive_storage: 0,
            input_over_page: 0,
        }
    }
    fn enter(&self, _: &App) {
        super::network_log(
            self.app,
            if self.calibre {
                b"Entering activity: CalibreConnect"
            } else {
                b"Entering activity: CrossPointWebServer"
            },
        );
        self.run(0, 0, Input::default())
    }
    fn input(&self, _: &App, input: Input) {
        self.run(2, 0, input)
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        paint::render(self)
    }
    fn exit(&self) {
        super::network_log(
            self.app,
            if self.calibre {
                b"Exiting activity: CalibreConnect"
            } else {
                b"Exiting activity: CrossPointWebServer"
            },
        );
        // Exit is under the app render lock. Stop sockets before DNS and radio.
        unsafe {
            (*self.transport.get()).server = None;
        }
        self.model.with(|m| m.running = false);
        self.run(1, 0, Input::default());
        if unsafe { (*self.transport.get()).fonts_released } {
            unsafe { settings::section::restore_ui_font(self.app) }
        }
        paint::forget(self);
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Closed
    }
    fn returned(&self, _: &App, result: ActivityResult) {
        let (event, value) = match result {
            ActivityResult::NetworkMode(mode) => (3, mode),
            ActivityResult::Closed => (5, 0),
            ActivityResult::SyncWifi(true) => (4, 0),
            ActivityResult::TransferWifi(network) => {
                // The result continuation owns the fixed copy until this call returns.
                self.model
                    .with(|m| m.network = unsafe { *network.as_ref() });
                (4, 1)
            }
            _ => return,
        };
        self.run(event, value, Input::default())
    }
    fn failed_push(&self) {
        self.failure()
    }
}
#[cfg(feature = "serial-control")]
impl super::ControlScreen for Transfer {
    fn control_screen(&self) -> super::session_name::Screen {
        use super::session_name::Screen;
        if self.calibre {
            Screen::Calibre
        } else {
            Screen::Transfer
        }
    }
}

impl Run<'_> {
    fn push(&self, child: Option<Owner>) {
        if let Some(owner) = child {
            self.owner.app.input.borrow_mut().reset();
            self.owner.app.navigation.queue(Transition::Push(owner));
        } else {
            self.owner.failure()
        }
    }
    fn details(&self, ap: bool) {
        let mut net = Network::default();
        crate::web::address(ap, &mut net.ip);
        unsafe {
            xp_web_ssid(ap, net.ssid.as_mut_ptr());
        }
        self.owner.model.with(|m| m.network = net)
    }
    fn release_fonts(&mut self) {
        let a = self.owner.app;
        let _guard = a.render_lock();
        unsafe {
            crate::font_sd::catalog::xp_sd_release_for_storage(a.resources.font_owner.get().cast());
            xp_web_font_released();
        }
        self.io.fonts_released = true;
    }
    #[cfg_attr(target_os = "none", cfg(not(crust_board)), inline(never))]
    fn start(&mut self) {
        let held = self.owner.app.snapshot(false, true, false).input.held;
        self.io.back = Inherited::new(held);
        self.io.server = Server::begin(!self.owner.calibre).ok();
        self.owner
            .model
            .with(|m| m.running = self.io.server.is_some());
    }
    fn stop_dns(&mut self) {
        let dns = mem::replace(&mut self.io.dns, ptr::null_mut());
        if !dns.is_null() {
            unsafe { xp_web_dns_stop(dns) }
        }
    }
    fn restart(&self, join: bool) {
        unsafe {
            let app = self.owner.app;
            if if join {
                xp_prepare_join_network()
            } else {
                (super::epub::manual_sync::XP_READER_SYNC.prepare_home)()
            } {
                let r = app.resources;
                r.popup_draw(r.translate(xp_core::i18n::ids::STR_LOADING_POPUP));
                (app.epub.restart_reader)(super::epub::abi::RestartPhase::Finish as u8);
            }
        }
    }
    fn pump(&mut self) {
        if let Some(s) = self.io.server.as_mut() {
            s.pump()
        }
    }
    /// True when a button needs the driver before the pass is over. This is a look
    /// only: an update here would make a second owner of the edges. `now` does not
    /// wait for the interval.
    #[inline(never)]
    fn give_way(&mut self, now: bool) -> bool {
        let app = self.owner.app;
        unsafe {
            (self.look.due(xp_web_ticks()) || now)
                && leave::gives_way(
                    app.runtime.contact(),
                    app.snapshot(false, true, false).input.held,
                )
        }
    }
}
impl web::Effects for Run<'_> {
    fn publish(&mut self, state: &web::State) {
        self.owner.model.with(|m| m.web = *state)
    }
    #[inline(never)]
    fn call(&mut self, operation: web::Call, value: u32) -> u32 {
        use web::Call::*;
        let app = self.owner.app;
        unsafe {
            match operation {
                Now => return xp_web_ticks(),
                Paint => app.request(false),
                EnterResources => {
                    activity_log(c"Enter", 0);
                    let _guard = app.render_lock();
                    crate::font_runtime::release(app.resources.font_owner.get().cast(), 1);
                    activity_log(c"SD caches released", 0);
                }
                ExitLogStart => activity_log(c"Exit", 0),
                ExitLogEnd => activity_log(c"Exit complete", 0),
                DnsStop => self.stop_dns(),
                MdnsEnd => xp_web_mdns_end(),
                PluginsRefresh => settings::section::refresh_plugins(),
                WifiPresent => return (xp_web_radio_mode() != 0).into(),
                WifiDisconnect => (app.epub.wifi_disconnect)(0),
                ApDisconnect => xp_web_ap_end(),
                Delay => (app.runtime.delay_ms)(value),
                Restart => self.restart(false),
                RestartJoin => self.restart(true),
                LogMode => activity_log(c"Mode", value),
                Home => {
                    app.go_home(0, false);
                }
                SelectModes => self.push(network_modes::select()),
                SelectCalibre => self.push(create(true, false)),
                WifiSta => xp_web_sta(),
                SelectWifi => self.push(wifi::transfer(false)),
                ApStartLog => activity_log(c"Starting AP", 0),
                WifiAp => xp_web_ap(),
                ApBegin => return xp_web_ap_begin().into(),
                ApDetails => self.details(true),
                MdnsRestart => {
                    xp_web_mdns_end();
                    xp_web_mdns_start()
                }
                DnsStart => {
                    self.stop_dns();
                    self.io.dns = xp_web_dns_start();
                    if self.io.dns.is_null() {
                        self.owner.failure()
                    }
                }
                ApReadyLog => activity_log(c"AP ready", 0),
                ServerBegin => {
                    self.release_fonts();
                    self.start()
                }
                ServerRunning => return self.io.server.is_some().into(),
                ServerDelete => {
                    self.io.server = None;
                    self.owner.model.with(|m| m.running = false);
                    let _guard = app.render_lock();
                    settings::section::restore_ui_font(app);
                    self.io.fonts_released = false;
                }
                ServerReadyLog => activity_log(c"Server started", 0),
                ServerErrorLog => activity_log(c"Server start failed", 0),
                WifiRssi => return xp_web_rssi() as u32,
                PluginDrain => crate::plugin::drain::after_join(),
                DnsNext => {
                    if !self.io.dns.is_null() {
                        xp_web_dns_next(self.io.dns)
                    }
                }
                WifiStatus => return xp_web_station_connected().into(),
                InputUpdate => {
                    app.poll_deferred();
                }
                ExitInput => {
                    let f = app.snapshot(false, true, false);
                    return (self.io.back.leaves(&f.input) || super::web_services::home_gesture())
                        .into();
                }
                Watchdog => xp_web_watchdog(),
                Yield => xp_web_yield(),
                HandleClient => self.pump(),
                ReadCancel => {
                    return self
                        .io
                        .server
                        .as_ref()
                        .is_some_and(|s| s.cancelled())
                        .into()
                }
                LogGap => activity_log(c"Pump gap", value),
                LogWifiLost => activity_log(c"Wi-Fi lost", value),
                LogAbandon => activity_log(c"Wi-Fi unavailable", value),
                LogRecovered => activity_log(c"Wi-Fi recovered", value),
                LogWeak => activity_log(c"Weak signal", value),
                OpdsActivity => {
                    if xp_web_radio_mode() != 0 {
                        (app.epub.wifi_disconnect)(0);
                        xp_web_off();
                    }
                    app.navigate(abi::Launch::new(abi::OPDS_PICKER, abi::LaunchPayload::None));
                }
                UsbActivity =>
                {
                    #[cfg(feature = "usb-msc")]
                    if let Some(owner) = super::usb::create() {
                        app.replace(owner);
                    } else {
                        self.owner.failure();
                    }
                }
                LogWifiResult => activity_log(c"Wi-Fi result", value),
                UsbSupported => return xp_web_usb_supported().into(),
                ApErrorLog => activity_log(c"AP failed", 0),
                GiveWay => return self.give_way(value != 0).into(),
                ClearConnection => self.owner.model.with(|m| m.network = Network::default()),
            }
        }
        0
    }
}

impl calibre::Effects for Run<'_> {
    fn upload(&mut self) -> calibre::Upload {
        self.owner.names(|names| {
            self.io
                .server
                .as_ref()
                .map_or_else(Default::default, |s| s.progress(names.upload.bytes()))
        })
    }
    fn publish(&mut self, state: &calibre::State, changes: u32) {
        let publish = || {
            self.owner.model.with(|m| {
                m.calibre = *state;
                if changes & calibre::CLEAR_ALL != 0 {
                    m.network = Network::default()
                }
            })
        };
        if changes == 0 {
            return publish();
        }
        let ok = self.owner.names(|names| {
            if changes & calibre::CLEAR_ALL != 0 {
                *names = Names::default()
            }
            for (name, completed, copy, clear) in [
                (
                    &mut names.upload,
                    false,
                    calibre::COPY_UPLOAD,
                    calibre::CLEAR_UPLOAD,
                ),
                (
                    &mut names.completed,
                    true,
                    calibre::COPY_COMPLETED,
                    calibre::CLEAR_COMPLETED,
                ),
            ] {
                if changes & copy != 0 {
                    if let Some(s) = self.io.server.as_ref() {
                        if name.assign(s.upload_name(completed)).is_err() {
                            return false;
                        }
                    }
                }
                if changes & clear != 0 {
                    name.clear()
                }
            }
            publish();
            true
        });
        if !ok {
            self.owner.failure()
        }
    }
    #[inline(never)]
    fn call(&mut self, operation: calibre::Call, value: u32) -> u32 {
        use calibre::Call::*;
        let a = self.owner.app;
        unsafe {
            match operation {
                Now => return xp_web_ticks(),
                Paint => a.request(false),
                WifiConnected => return xp_web_station_connected().into(),
                WifiPresent => return (xp_web_radio_mode() != 0).into(),
                WifiDisconnect => (a.epub.wifi_disconnect)(0),
                Delay => (a.runtime.delay_ms)(value),
                Restart => self.restart(false),
                MdnsEnd => xp_web_mdns_end(),
                MdnsBegin => xp_web_mdns_start(),
                CacheRelease => self.release_fonts(),
                ServerBegin => self.start(),
                ServerRunning => return self.io.server.is_some().into(),
                HandleClient => self.pump(),
                Watchdog => xp_web_watchdog(),
                Yield => xp_web_yield(),
                Back => return (a.snapshot(false, true, false).input.pressed & BACK != 0).into(),
                DropUpload => {} // Upload names were borrowed only while publishing.
                Finish => {
                    a.input.borrow_mut().reset();
                    a.navigation.queue(Transition::Pop);
                }
                ConnectedDetails => self.details(false),
                SelectWifi => self.push(wifi::transfer(true)),
                LogGap => activity_log(c"Calibre pump gap", value),
                GiveWay => return self.give_way(false).into(),
            }
        }
        0
    }
}

#[cfg(crust_shipping)]
use crate::net_log::activity as activity_log;
#[cfg(not(crust_shipping))]
fn activity_log(message: &core::ffi::CStr, value: u32) {
    // SAFETY: host observer consumes the literal synchronously.
    unsafe { xp_web_activity_log(message.as_ptr(), value) }
}

// The bare board can run out of radio memory after reserving the listeners.
// Report that failure before announcing a running server to either owner.
#[cfg(all(crust_board, target_os = "none"))]
impl Run<'_> {
    #[inline(never)]
    fn start(&mut self) {
        let held = self.owner.app.snapshot(false, true, false).input.held;
        self.io.back = Inherited::new(held);
        self.io.server = Server::begin(!self.owner.calibre).ok();
        if crate::take_web_allocation_failure() {
            self.owner.failure();
            self.io.server = None;
        }
        self.owner
            .model
            .with(|m| m.running = self.io.server.is_some());
    }
}
