use super::{super::lwip::Network, Page::*, *};
#[cfg(crust_shipping)]
use crate::net_log::{life as xp_web_life_log, transport as xp_web_transport_error};
use lifecycle::Log;
use wire::session::{Clock, Phase, Session};
#[cfg(not(crust_board))]
fn log(event: Log) {
    xp_web_life_log(event, 0)
}

unsafe extern "C" {
    #[cfg(not(crust_shipping))]
    safe fn xp_web_life_log(event: Log, value: u32);
    fn xp_web_hostname() -> *const c_char;
    fn xp_web_radio_mode() -> u32;
    fn xp_web_station_connected() -> bool;
    fn xp_web_wifi_awake();
    fn xp_web_delay(ms: u32);
    #[cfg(not(crust_shipping))]
    safe fn xp_web_transport_error(memory: bool);
}

impl<S: Sockets> Client for Http<'_, S> {
    fn connected(&self) -> bool {
        Http::connected(self)
    }
    fn suspend(&mut self, app: &mut Handlers) -> wire::Result<()> {
        Http::suspend(self, app)
    }
    fn resume(&mut self) -> bool {
        Http::resume(self).is_ok()
    }
    fn copy_file(&mut self, path: &CStr) -> bool {
        Http::copy_file(self, path)
    }
}
impl Context<'_> {
    #[inline(never)]
    fn route(&mut self, route: Route) -> Result<()> {
        let action = match route {
            Route::Application(action) => action,
            Route::Dav(method) => return self.dav(method),
            Route::Fallback => {
                self.route_request().files(6);
                return Ok(());
            }
        };
        // Routes stay statically visible. A POST with no multipart files
        // still receives the final action, as it did in the native dispatcher.
        unsafe {
            match action {
                A::Root => self.page(Home),
                A::FileList => self.page(Files),
                A::Jszip => self.page(Jszip),
                A::PageCss => self.page(Css),
                A::PageIcons => self.page(Icons),
                A::PageIcon => self.page(Icon),
                A::PageEpubOptimizer => self.page(EpubOptimizer),
                A::PagePluginHost => self.page(PluginHost),
                A::PagePlugins => self.page(Plugins),
                A::Status => self.status(),
                A::Download => self.route_request().files(0),
                A::CreateFolder => self.route_request().files(1),
                A::Rename => self.route_request().files(2),
                A::Move => self.route_request().files(3),
                A::Delete => self.route_request().files(4),
                A::FileListData => self.route_request().files(5),
                A::UploadPost => self.upload(4, &[], &[]),
                A::SettingsPage => self.config(8)?,
                A::GetSettings => self.config(0)?,
                A::PostSettings => self.config(1)?,
                A::GetOpdsServers => self.config(2)?,
                A::PostOpdsServer => self.config(3)?,
                A::DeleteOpdsServer => self.config(4)?,
                A::GetWifiNetworks => self.config(5)?,
                A::PostWifiNetwork => self.config(6)?,
                A::DeleteWifiNetwork => self.config(7)?,
                A::FontsPage => self.fonts(2),
                A::FontList => self.fonts(0),
                A::FontDelete => self.fonts(1),
                A::FontUpload => self.font_upload(4, EMPTY, &[]),
                A::PluginList => self.plugins(0),
                A::PluginFile => self.plugins(1),
                A::BookKey => self.plugins(2),
                A::PluginRunnerPage => self.plugins(3),
                A::PluginFs => self.plugin_upload(4, &[]),
                A::PluginJobSubmit => self.job(0),
                A::PluginJobClaim => self.job(1),
                A::PluginJobComplete => self.job(2),
                A::PluginJobStatus => self.job(3),
                A::Relay => self.relay()?,
                A::Crypto => self.crypto()?,
                A::Fetch => self.fetch()?,
            }
        }
        Ok(())
    }
}
impl Service for Handlers {
    fn dispatch<S: Sockets>(
        &mut self,
        req: wire::Request,
        ap: bool,
        out: &mut Http<'_, S>,
    ) -> wire::Result<()> {
        let redirect = req.redirect(ap);
        let route = req.route;
        let usage = match route {
            Route::Application(A::UploadPost) => Use::Upload,
            Route::Application(A::FontUpload) => Use::Font,
            Route::Application(A::PluginFs) => Use::Plugin,
            _ => Use::General,
        };
        let mut c = Context::new(
            self,
            Channel::Http {
                request: Some(req),
                client: out,
            },
            usage,
        );
        if redirect {
            let mut url = [0u8; 24];
            url[..7].copy_from_slice(b"http://");
            let n = crate::web::address(true, &mut url[7..]);
            url[7 + n] = b'/';
            c.reply.header(b"Location", &url[..8 + n]);
            c.send(302, b"text/plain", b"");
        } else if c.route(route).is_err() {
            c.send(503, b"text/plain", unsafe {
                CStr::from_ptr(xp_web_memory_error()).to_bytes()
            });
        }
        if c.failed {
            return Err(wire::Error::Stalled);
        }
        mem::take(&mut c.reply).finish(&mut c.channel)
    }
    fn select_client(&mut self, id: usize) {
        self.client = id as u8
    }
    fn active(&self) -> bool {
        self.ws.active
    }
    fn file_open(&self) -> bool {
        self.files.ws_open()
    }
    fn abort(&mut self) {
        self.client = 255;
        let _ = Context::new(self, Channel::Stop, Use::Ws).websocket(4, &[]);
    }
    fn hostname(&self) -> &[u8] {
        let host = unsafe { xp_web_hostname() };
        if host.is_null() {
            &[]
        } else {
            unsafe { CStr::from_ptr(host).to_bytes() }
        }
    }
    fn failure(&mut self, error: wire::Error) {
        xp_web_transport_error(error == wire::Error::Limit)
    }
}
struct LoopClock;
impl Clock for LoopClock {
    fn phase(&self, phase: Phase) {
        log(match phase {
            Phase::StartWs => Log::StartWs,
            Phase::WsStarted => Log::WsStarted,
            Phase::Discovery(ok) => return xp_web_life_log(Log::Discovery, ok as u32),
            Phase::WsStopping => Log::WsStopping,
            Phase::WsStopped => Log::WsStopped,
            Phase::HttpStopped => Log::AfterStop,
            Phase::Suspended => Log::Suspended,
            Phase::RestartFailed => Log::RestartOom,
            Phase::Resumed => Log::Resumed,
        });
    }
    fn now(&self) -> u32 {
        unsafe { xp_web_ticks() }
    }
    fn delay(&self, ms: u32) {
        unsafe { xp_web_delay(ms) }
    }
    fn yield_task(&self) {
        unsafe { xp_web_yield() }
    }
}

pub(crate) struct Server {
    io: Network<LoopClock>,
    session: Session<Network<LoopClock>>,
    app: Handlers,
}
impl Server {
    pub(crate) fn cancelled(&self) -> bool {
        self.app.cancel_latch == Some(1)
    }
    pub(crate) fn progress(&self, current: &[u8]) -> xp_ui::network::calibre::Upload {
        let ws = &self.app.ws;
        xp_ui::network::calibre::Upload {
            received: ws.received as u32,
            total: ws.total as u32,
            completed_at: ws.completed_at,
            in_progress: ws.active.into(),
            filename_changed: (self.upload_name(false) != current).into(),
            reserved: [0; 2],
        }
    }
    pub(crate) fn upload_name(&self, completed: bool) -> &[u8] {
        let field = if completed {
            Field::WsCompleteName
        } else {
            Field::WsName
        };
        self.app.text[field as usize]
            .strip_suffix(&[0])
            .unwrap_or_default()
    }

    pub(crate) fn begin(transfer: bool) -> Result<Box<Self>> {
        let mode = unsafe { xp_web_radio_mode() };
        let Some(ap) = lifecycle::network(mode as usize, || unsafe { xp_web_station_connected() })
        else {
            xp_web_life_log(Log::NoNetwork, mode);
            return Err(());
        };
        log(Log::BeforeBegin);
        xp_web_life_log(Log::Network, ap as u32);
        log(Log::CreateHttp);
        let server = Self::allocate(ap, transfer);
        unsafe {
            xp_web_wifi_awake();
        }
        log(Log::AfterAllocate);
        let Some(mut server) = server else {
            log(Log::HttpOom);
            return Err(());
        };
        server.session.start(&server.io, ap).map_err(|_| ())?;
        log(Log::Started);
        xp_web_life_log(Log::Addresses, ap as u32);
        log(Log::AfterBegin);
        Ok(server)
    }
    #[inline(never)]
    fn allocate(ap: bool, transfer: bool) -> Option<Box<Self>> {
        let mut app = Handlers::new(ap).ok()?;
        app.cancel_latch = transfer.then_some(0);
        unsafe {
            crate::app::stable_owner::allocate(|server: *mut Self| {
                ptr::addr_of_mut!((*server).io).write(Network(LoopClock));
                ptr::addr_of_mut!((*server).session).write(Session::default());
                ptr::addr_of_mut!((*server).app).write(app);
            })
        }
    }
    pub(crate) fn pump(&mut self) {
        if !self.session.running() {
            return;
        }
        if lifecycle::debug_due(self.io.now()) {
            log(Log::Active);
            lifecycle::debug_at(self.io.now());
        }
        self.app.http_oom = false;
        self.app.failed_part = false;
        self.app.upload.success = false;
        self.app.connected = true;
        self.app.cancelled = false;
        self.session.pump(&self.io, &mut self.app)
    }
    pub(crate) fn stop(&mut self) {
        if !self.session.running() {
            log(Log::AlreadyStopped);
            return;
        }
        log(Log::Stopping);
        log(Log::BeforeStop);
        self.session.stop(&self.io, &mut self.app);
        log(Log::Deleted);
        log(Log::AfterDelete);
        log(Log::Final);
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(feature = "web-session-test")]
#[no_mangle]
pub extern "C" fn xp_test_web_pumps(count: usize) -> bool {
    let Ok(mut server) = Server::begin(true) else {
        return false;
    };
    for _ in 0..count {
        server.pump();
    }
    server.stop();
    true
}

#[cfg(crust_board)]
fn log(event: Log) {
    if matches!(event, Log::HttpOom) {
        crate::web_allocation_failed();
    }
    xp_web_life_log(event, 0)
}
