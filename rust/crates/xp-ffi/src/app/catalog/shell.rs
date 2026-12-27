#![allow(unsafe_code)]
//! Browser-kind catalog shell: the Rust owner of what native CatalogActivity
//! and CatalogUiActivity give the OPDS browser, the plugin catalog and the
//! Hub installer. The shell owns the model, scene, Wi-Fi and search children,
//! download progress and the X3 band replay. A screen kind supplies rows,
//! texts and protocol actions through `Screen` and `Rows`, statically
//! dispatched. See /tmp/crust/keep/catalog-shell-api.md for the contract.
//!
//! Locks, in order: render token -> visit lock -> model cell. Loop-side
//! `Screen` hooks run without the visit lock so the render task can paint a
//! status line during blocking work. A screen changes render-visible data
//! only inside `Shell::rows`, which holds the visit lock.
use super::super::{
    abi, app, keyboard, resources::Text, settings::NativeMemory, ActivityResult, App, ModelCell,
    Owner, Session, Transition,
};
use crate::settings::opds::device as servers;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::{
    catalog::{
        driver,
        hits::Hits,
        network::{self, Command, Event},
        state::*,
    },
    model::{Input, BACK},
    runtime::{Publication as Published, SceneGate},
    settings::root::Commands,
};

#[cfg(feature = "ui-oracle")]
pub(in crate::app) mod oracle;
pub(in crate::app) mod paint;
mod physical;
pub(in crate::app) mod transfer;
use physical::XP_CATALOG_PHYSICAL as PHYSICAL;

/// Shared text handles. A screen may answer any of them from `Rows::text`
/// first; the shell answers the rest exactly as CatalogActivity and
/// CatalogUiActivity do today.
pub(in crate::app) mod handle {
    pub const HEADER: u32 = 0x8000_0001;
    pub const FOOTER: u32 = 0x8000_0002;
    pub const STATUS: u32 = 0x8000_0003;
    pub const EMPTY: u32 = 0x8000_0004;
    pub const ERROR_TITLE: u32 = 0x8000_0005;
    pub const ERROR: u32 = 0x8000_0006;
    pub const TAP_TO_RETRY: u32 = 0x8000_0007;
    pub const DOWNLOADING: u32 = 0x8000_0008;
    pub const BYTES: u32 = 0x8000_0009;
    pub const CANCEL: u32 = 0x8000_000a;
    pub const URL_HINT: u32 = 0x8000_000b;
    pub const PAGE: u32 = 0x8000_000c;
    pub const PAGE_FIRST: u32 = 0x8000_0010;
    pub const PAGE_LAST: u32 = 0x8000_0013;
    pub const QR_URL: u32 = 0x8000_0014;
    pub const QR: u32 = 0x8000_0017;
    pub const BASE_FOOTER: u32 = 0x8000_001c;
}

/// One footer slot before button remapping.
#[derive(Clone, Copy)]
pub(in crate::app) enum Label {
    Empty,
    Id(u16),
}
pub(in crate::app) type Footer = [Label; 4];

/// One list row. Null fields are absent; empty strings are treated as absent.
#[derive(Clone, Copy)]
pub(in crate::app) struct Row {
    pub label: *const c_char,
    pub subtitle: *const c_char,
    pub value: *const c_char,
    pub heading: *const c_char,
}

/// Render-visible screen data. Read on the render task under the visit lock
/// with the painted state snapshot, never the live model.
pub(in crate::app) trait Rows: 'static {
    /// listCount: rows in the current mode; zero disables the list.
    fn count(&self, state: &State) -> u16;
    /// prepareRows: called once per frame before any other read.
    fn prepare(&mut self, _state: &State) {}
    /// rowAt.
    fn row(&self, state: &State, index: u16) -> Option<Row>;
    /// headerTitle, valid until the next `prepare`.
    fn title(&self, state: &State) -> *const c_char;
    /// catalogText override, including the truncation notice
    /// (XP_UI_CATALOG_TRUNCATION) and QR_URL. None falls back to the shell.
    fn text(&self, _state: &State, _handle: u32) -> Option<*const c_char> {
        None
    }
    /// footerLabels. None uses the shell default (Back, Select, Up, Down).
    fn footer(&self, _state: &State) -> Option<Footer> {
        None
    }
    /// hasSearch. The header search button shows only in BROWSING.
    fn search(&self) -> bool {
        false
    }
    /// pageLinks mask: 1 first, 2 previous, 4 next, 8 last.
    fn page_links(&self, _state: &State) -> u8 {
        0
    }
    /// pageNumbers (current, total) for the PAGE handle "%d/%d".
    fn page_numbers(&self, _state: &State) -> (i32, i32) {
        (0, 0)
    }
}

/// Results of children that the screen pushed itself.
pub(in crate::app) enum Returned<'a> {
    /// Keyboard pushed by `Shell::keyboard`; None when cancelled.
    Keyboard(Option<&'a [u8]>),
    /// Any other child pushed by `Shell::push`, delivered unchanged.
    Other(ActivityResult),
}

/// Loop-side behaviour of one catalog kind.
pub(in crate::app) trait Screen: Sized + 'static {
    const REPLAY: crate::app::koreader_view::replay::Replay;
    type Rows: Rows;
    /// Activity name for the "Entering activity: NAME" log lines.
    const NAME: &'static [u8];
    /// abi kind in facts (abi::OPDS, abi::PLUGINS); selects the Home menu.
    const APP_KIND: u8;
    /// xp_ui catalog kind: BROWSER, PLUGINS or HUB.
    const UI_KIND: u8;

    /// onEnter after the shell reserved its commands and reset selection.
    /// When the command arena cannot be reserved the shell calls `back`
    /// instead and never calls `enter`, as CatalogUiActivity::onEnter does.
    fn enter(&mut self, shell: &Shell<Self>);
    /// onExit before the shell's radio decision (Wi-Fi off and restart).
    fn exit(&mut self, _shell: &Shell<Self>) {}
    /// activateIndex.
    fn activate(&mut self, shell: &Shell<Self>, index: i32);
    /// onBackButton with the held time of Back in ms.
    fn back(&mut self, shell: &Shell<Self>, held_ms: u32);
    /// Effects the shell does not own: PAGE (value 0..3), COMPLETE, REDRAW,
    /// POLL_AUTH, UNINSTALL, HUB_OPTION. SEARCH, RETRY and CANCEL_TRANSFER
    /// are handled by the shell.
    fn effect(&mut self, _shell: &Shell<Self>, _action: driver::Action, _value: i32) {}
    /// startBrowse, after the Wi-Fi check.
    fn browse(&mut self, shell: &Shell<Self>);
    /// retryBrowse, after the Wi-Fi check with retry set.
    fn retry(&mut self, shell: &Shell<Self>) {
        self.browse(shell)
    }
    /// Keyboard prefill when search opens.
    fn search_prefill(&self, _out: &mut Text) -> bool {
        true
    }
    /// Navigation dropped a queued child before it could enter.
    fn failed_push(&mut self) {}
    /// performSearch; called for every confirmed search, also when empty.
    fn search(&mut self, _shell: &Shell<Self>, _query: &[u8]) {}
    /// downloadFinished(cancelled) from `Shell::finish_download`.
    fn download_finished(&mut self, _shell: &Shell<Self>, _cancelled: bool) {}
    /// wifiSelectionCancelled. Default fails with STR_WIFI_CONN_FAILED.
    fn wifi_cancelled(&mut self, shell: &Shell<Self>) {
        shell.fail(STR_WIFI_CONN_FAILED, b"")
    }
    /// A child pushed by the screen returned.
    fn returned(&mut self, _shell: &Shell<Self>, _result: Returned<'_>) {}
    /// handleCustomInput: runs before list input each loop pass. Return true
    /// to consume the pass.
    fn custom_input(&mut self, _shell: &Shell<Self>, _input: &Input) -> bool {
        false
    }
}

/// HttpDownloader::DownloadError, same numbers.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Download {
    Ok = 0,
    HttpError = 1,
    FileError = 2,
    Aborted = 3,
    Unauthorized = 4,
    RequestTooLarge = 5,
}
impl Download {
    fn from_code(code: u32) -> Self {
        match code {
            0 => Self::Ok,
            2 => Self::FileError,
            3 => Self::Aborted,
            4 => Self::Unauthorized,
            5 => Self::RequestTooLarge,
            _ => Self::HttpError,
        }
    }
}

/// One file transfer, as CatalogActivity::downloadFile takes it.
pub(in crate::app) struct Transfer<'a> {
    pub url: &'a [u8],
    pub dest: &'a [u8],
    pub user: &'a [u8],
    pub password: &'a [u8],
    pub headers: &'a [(&'a [u8], &'a [u8])],
    /// POST body and content type; None is a GET.
    pub post: Option<(&'a [u8], &'a [u8])>,
    /// Receives the Content-Disposition header when Some.
    pub disposition: Option<&'a mut Text>,
}

/// Keyboard launch for screen-owned text entry.
pub(in crate::app) struct Keyboard<'a> {
    pub title: &'a [u8],
    pub initial: &'a [u8],
    pub maximum: u16,
    pub password: bool,
}

/// The outstanding child, if any. Results are routed by this, not by type.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Child {
    None,
    Wifi,
    Search,
    Screen,
}

struct Model {
    state: State,
    hits: Hits,
    ready: bool,
    gate: SceneGate,
}

/// CatalogActivity strings painted by handle. Changed only under the visit
/// lock; read by the render task under the same lock.
#[derive(Default)]
struct Texts {
    status: Text,
    error: Text,
    bytes: [u8; 24],
    page: [u8; 24],
}

/// The session object. Owns the screen, its rows, the catalog model and the
/// presentation. Methods are the protected CatalogActivity helpers.
pub(in crate::app) struct Shell<S: Screen> {
    texts: UnsafeCell<Texts>,
    screen: UnsafeCell<S>,
    rows: UnsafeCell<S::Rows>,
    control: Control,
    frame: UnsafeCell<paint::Frame>,
    // cancelDownload. The transfer reads it through a raw pointer.
    cancel: UnsafeCell<bool>,
    home_after_cancel: Cell<bool>,
    last_status: Cell<i32>,
    // HttpDownloader's lastStatus value: the last status any transfer of
    // this visit published, kept when a later transfer publishes none.
    status_value: Cell<i32>,
    last_redirected: Cell<bool>,
    child: Cell<Child>,
    in_input: Cell<bool>,
    // setResult: Some(cancelled) once a screen set it.
    result: Cell<Option<bool>>,
}

/// The visit lock, model and command arena do not depend on the screen kind.
pub(in crate::app) struct Control {
    app: &'static App,
    model: ModelCell<Model>,
    mutex: UnsafeCell<MaybeUninit<[usize; 8]>>,
    // Loop-task re-entry count. Only the loop task touches it, and only
    // while it holds the visit lock.
    depth: Cell<u8>,
    commands: UnsafeCell<Commands<NativeMemory>>,
    capacity: Cell<u16>,
}

impl<S: Screen> core::ops::Deref for Shell<S> {
    type Target = Control;

    fn deref(&self) -> &Control {
        &self.control
    }
}

/// Visit lock guard. Loop-side guards nest; the render task never nests.
pub(in crate::app) struct Visit<'a> {
    control: &'a Control,
    nested: bool,
}
impl Drop for Visit<'_> {
    fn drop(&mut self) {
        if self.nested {
            self.control.depth.set(self.control.depth.get() - 1);
            return;
        }
        self.control.depth.set(0);
        unsafe { servers::xp_servers_lock_visit(self.control.mutex.get().cast(), false) }
    }
}
struct RenderVisit<'a>(*mut c_void, core::marker::PhantomData<&'a ()>);
impl Drop for RenderVisit<'_> {
    fn drop(&mut self) {
        unsafe { servers::xp_servers_lock_visit(self.0, false) }
    }
}

impl Control {
    /// Loop-side visit lock (CatalogUiActivity::ResourceLock).
    pub(in crate::app) fn visit(&self) -> Visit<'_> {
        let depth = self.depth.get();
        if depth != 0 {
            self.depth.set(depth + 1);
            return Visit {
                control: self,
                nested: true,
            };
        }
        unsafe { servers::xp_servers_lock_visit(self.mutex.get().cast(), true) }
        self.depth.set(1);
        Visit {
            control: self,
            nested: false,
        }
    }

    /// setState.
    pub(in crate::app) fn set_mode(&self, mode: u8) {
        let _visit = self.visit();
        self.model.with(|m| m.state.set_mode(mode));
    }

    fn transition(&self, event: Event) -> Command {
        let _visit = self.visit();
        self.model
            .with(|m| network::next(Some(&mut m.state), event))
    }

    // CatalogUiActivity::reserveCommands. The caller holds the visit lock.
    fn reserve(&self, count: u16) -> bool {
        let arena = unsafe { &mut *self.commands.get() };
        if arena.reserve(count) {
            self.capacity.set(arena.capacity());
            return true;
        }
        if count <= 128 {
            self.capacity.set(count);
            let mut line = [0u8; 48];
            let mut w = Writer::new(&mut line);
            w.bytes(b"Cannot allocate ");
            w.number(u32::from(count) * core::mem::size_of::<xp_ui::scene::Command>() as u32);
            w.bytes(b" command bytes");
            let n = w.at;
            self.log(1, b"RUI", &line[..n]);
        }
        false
    }

    #[cfg_attr(not(xp_log_level = "2"), inline(always))]
    pub(in crate::app) fn log(&self, severity: u8, tag: &[u8], message: &[u8]) {
        unsafe {
            self.app.epub.log_line(
                severity,
                abi::Text::from_bytes(tag),
                abi::Text::from_bytes(message),
            )
        }
    }
}

impl<S: Screen> Drop for Shell<S> {
    fn drop(&mut self) {
        unsafe { servers::xp_servers_destroy_visit(self.mutex.get().cast()) }
    }
}

impl<S: Screen> Shell<S> {
    /// Allocate a session owner. None on allocation failure; nothing is
    /// pushed. The caller queues the transition.
    pub(in crate::app) fn create(screen: S, rows: S::Rows) -> Option<Owner> {
        let app = app()?;
        let mut state = State::new(S::UI_KIND, -1, 0);
        // CatalogActivity starts every non-browser kind in LOADING.
        if S::UI_KIND != BROWSER {
            state.set_mode(LOADING);
        }
        let capacity = xp_ui::catalog::presentation::initial_capacity(S::UI_KIND);
        unsafe {
            Owner::session(|p: *mut Self| {
                (&raw mut (*p).control.app).write(app);
                (&raw mut (*p).control.model).write(ModelCell::new(
                    Model {
                        state,
                        hits: Hits::default(),
                        ready: false,
                        gate: SceneGate::default(),
                    },
                    app.runtime,
                ));
                servers::xp_servers_init_visit((&raw mut (*p).control.mutex).cast());
                (&raw mut (*p).control.depth).write(Cell::new(0));
                (&raw mut (*p).texts).write(UnsafeCell::new(Texts::default()));
                (&raw mut (*p).screen).write(UnsafeCell::new(screen));
                (&raw mut (*p).rows).write(UnsafeCell::new(rows));
                (&raw mut (*p).control.commands).write(UnsafeCell::new(Commands::new()));
                (&raw mut (*p).control.capacity).write(Cell::new(capacity));
                paint::Frame::init((&raw mut (*p).frame).cast());
                (&raw mut (*p).cancel).write(UnsafeCell::new(false));
                (&raw mut (*p).home_after_cancel).write(Cell::new(false));
                (&raw mut (*p).last_status).write(Cell::new(0));
                (&raw mut (*p).status_value).write(Cell::new(0));
                (&raw mut (*p).last_redirected).write(Cell::new(false));
                (&raw mut (*p).child).write(Cell::new(Child::None));
                (&raw mut (*p).in_input).write(Cell::new(false));
                (&raw mut (*p).result).write(Cell::new(None));
            })
        }
    }

    fn raw(&self) -> *mut c_void {
        ptr::from_ref(self).cast_mut().cast()
    }

    fn render_visit(&self) -> RenderVisit<'_> {
        let p = self.mutex.get().cast();
        unsafe { servers::xp_servers_lock_visit(p, true) }
        RenderVisit(p, core::marker::PhantomData)
    }

    // Only take a fresh loan at a loop dispatch boundary. Synchronous Wi-Fi
    // and download callbacks must reborrow the screen held by their caller.
    #[allow(clippy::mut_from_ref)]
    fn screen(&self) -> &mut S {
        unsafe { &mut *self.screen.get() }
    }

    /// Run `f` with the render-visible rows under the visit lock.
    pub(in crate::app) fn rows<R>(&self, f: impl FnOnce(&mut S::Rows, &mut State) -> R) -> R {
        let _visit = self.visit();
        let mut state = self.model.with(|m| m.state);
        let result = f(unsafe { &mut *self.rows.get() }, &mut state);
        self.model.with(|m| m.state = state);
        result
    }
    /// Read the live model under the model lock.
    pub(in crate::app) fn state<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        self.model.with(|m| f(&mut m.state))
    }
    /// requestUpdate(immediate).
    pub(in crate::app) fn request(&self, immediate: bool) {
        self.app.request(immediate)
    }
    /// requestUpdateAndWait: paint now and block until the frame is shown.
    /// Never call it while holding the visit lock.
    pub(in crate::app) fn request_and_wait(&self) {
        unsafe { (self.app.epub.child_selection_physical.wait_paint)() }
    }
    /// setResult with only isCancelled set; the parent receives
    /// `ActivityResult::CatalogClosed(cancelled)` in `Screen::returned`. Without it
    /// the parent receives `ActivityResult::Closed`.
    pub(in crate::app) fn set_result(&self, cancelled: bool) {
        self.result.set(Some(cancelled))
    }
    fn texts(&self) -> &mut Texts {
        unsafe { &mut *self.texts.get() }
    }
    /// fail(message, detail): ERROR with "message (detail)".
    pub(in crate::app) fn fail(&self, message: u16, detail: &[u8]) {
        {
            let _visit = self.visit();
            self.model.with(|m| m.state.set_mode(ERROR));
            let translated = self.translate(message).to_bytes();
            super::error_text(&mut self.texts().error, message, translated, detail);
        }
        self.request(false)
    }

    #[inline(never)]
    fn prepare_loading(&self) -> bool {
        let _visit = self.visit();
        self.model.with(|m| m.state.set_mode(LOADING));
        self.texts()
            .status
            .assign(self.translate(STR_LOADING).to_bytes())
            .is_ok()
    }

    /// beginLoading: LOADING with STR_LOADING, immediate redraw. False when
    /// the status text could not be copied.
    pub(in crate::app) fn begin_loading(&self) -> bool {
        let copied = self.prepare_loading();
        self.request(true);
        copied
    }

    /// The renderer reads the current target when it runs. Keep the browser
    /// current until Loading has painted, without holding the visit lock.
    pub(super) fn begin_details(&self) -> bool {
        if !self.prepare_loading() {
            self.request(true);
            return false;
        }
        self.request_and_wait();
        true
    }

    /// Status line text (STATUS handle). Safe while the loop is blocked.
    /// False when the text could not be copied.
    pub(in crate::app) fn set_status(&self, text: &[u8]) -> bool {
        let _visit = self.visit();
        self.texts().status.assign(text).is_ok()
    }
    pub(in crate::app) fn set_status_id(&self, id: u16) -> bool {
        self.set_status(self.translate(id).to_bytes())
    }
    /// A failed sign-in status copy must also stop the download retry.
    pub(in crate::app) fn status_failed(&self) -> bool {
        self.state(|s| s.mode == ERROR)
    }
    /// Copy of the status line, to restore it after a sign-in.
    pub(in crate::app) fn status(&self, out: &mut Text) -> bool {
        let _visit = self.visit();
        out.assign(self.texts().status.bytes()).is_ok()
    }
    /// True if the caller can browse or retry now. Otherwise push the Wi-Fi picker.
    pub(in crate::app) fn check_wifi(&self, retry: bool) -> bool {
        let wifi = |q| unsafe { (PHYSICAL.wifi)(q) } != 0;
        let mut command = network::next(
            None,
            Event::WifiStatus {
                connected: wifi(physical::WIFI_CONNECTED),
            },
        );
        if command == Command::CheckAddress {
            command = network::next(
                None,
                Event::Address {
                    nonzero: wifi(physical::WIFI_ADDRESS),
                    retry,
                },
            );
        }
        if command == Command::PickWifi {
            self.launch_wifi();
            return false;
        }
        true
    }
    fn launch_wifi(&self) {
        let wifi = super::super::wifi::catalog_child();
        if self.transition(Event::WifiAllocated(wifi.is_some())) != Command::Push {
            self.log_error(b"OOM: Wi-Fi selection");
            self.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        self.request(false);
        let Some(owner) = wifi else { return };
        self.child.set(Child::Wifi);
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Push(owner));
    }
    /// launchSearch with Screen::search_prefill.
    pub(in crate::app) fn launch_search(&self) {
        let mut initial = Text::default();
        if !self.screen().search_prefill(&mut initial) {
            self.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        let launched = unsafe {
            let title = self.app.resources.translate(STR_SEARCH);
            let launch = keyboard::Launch {
                title,
                initial: initial.wire(),
                maximum: 0,
                input_type: 0,
            };
            keyboard::launch(&launch)
        };
        if self.transition(Event::KeyboardAllocated(launched)) != Command::Push {
            self.log_error(b"OOM: search keyboard");
            self.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        self.child.set(Child::Search);
        self.request(false);
    }
    /// releaseEntries / closeRouting: no touch routing until the next
    /// render; `reset` also resets the selection.
    pub(in crate::app) fn close_routing(&self, reset: bool) {
        self.model.with(|m| {
            m.ready = false;
            if reset {
                m.state.select(0, true)
            }
        })
    }
    /// Release the SD font caches under the render lock before a TLS fetch.
    pub(in crate::app) fn release_font_caches(&self) {
        unsafe {
            let _lock = super::super::RenderGuard {
                token: (self.app.runtime.render_lock)(),
                runtime: self.app.runtime,
            };
            // FontCacheManager::releaseSdFontCaches
            let fonts = self.app.resources.font_owner.get();
            if !fonts.is_null() {
                crate::font_runtime::release(fonts.cast(), 1);
            }
        }
    }
    /// beginDownload(title). False when the title could not be copied.
    pub(in crate::app) fn begin_download(&self, title: &[u8]) -> bool {
        let visit = self.visit();
        let command = self.transition(Event::BeginDownload);
        let copied = self.texts().status.assign(title).is_ok();
        unsafe { *self.cancel.get() = false };
        self.home_after_cancel.set(false);
        if command == Command::Redraw {
            if S::APP_KIND == abi::OPDS && copied {
                // The renderer needs the visit lock. Finish the title frame
                // before a fast challenge can replace it with sign-in status.
                drop(visit);
                self.request_and_wait();
            } else {
                self.request(true);
            }
        }
        copied
    }
    /// downloadFile, with the heap floors and the progress and cancel pump.
    pub(in crate::app) fn download(&self, transfer: Transfer<'_>) -> Download {
        transfer::run(self, transfer)
    }
    /// lastDownloadStatus of the last `download`.
    pub(in crate::app) fn last_status(&self) -> i32 {
        self.last_status.get()
    }
    /// HttpDownloader::lastAnswerRedirected of the last `download`.
    pub(in crate::app) fn last_redirected(&self) -> bool {
        self.last_redirected.get()
    }
    /// cancelDownload; stays set after the transfer returns.
    pub(in crate::app) fn cancel_requested(&self) -> bool {
        unsafe { ptr::read_volatile(self.cancel.get()) }
    }
    /// Return the cancellation flag for the current screen. Home and errors
    /// are handled here and do not call the screen back.
    pub(in crate::app) fn finish_download(&self, result: Download, detail: &[u8]) -> Option<bool> {
        let command = network::next(
            None,
            Event::Finish {
                result: result as u32,
                home: self.home_after_cancel.get(),
            },
        );
        match command {
            Command::Home => self.go_home(),
            Command::Complete | Command::Cancelled => {
                return Some(command == Command::Cancelled);
            }
            _ => {
                let mut line = [0u8; 40];
                let n = format_failed(&mut line, result as u32);
                self.log_error(&line[..n]);
                self.fail(
                    if command == Command::RequestTooLarge {
                        STR_FETCH_FEED_FAILED
                    } else {
                        STR_DOWNLOAD_FAILED
                    },
                    detail,
                )
            }
        }
        None
    }
    /// Push a screen-owned child; its result arrives in Screen::returned.
    pub(in crate::app) fn push(&self, child: Owner) -> bool {
        self.child.set(Child::Screen);
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Push(child));
        true
    }
    /// Push a screen-owned keyboard; Returned::Keyboard on return.
    pub(in crate::app) fn keyboard(&self, launch: &Keyboard<'_>) -> bool {
        let Ok(title) = Text::copy(launch.title) else {
            return false;
        };
        let Ok(initial) = Text::copy(launch.initial) else {
            return false;
        };
        let pushed = keyboard::launch(&keyboard::Launch {
            title: title.wire(),
            initial: initial.wire(),
            maximum: launch.maximum.into(),
            input_type: u8::from(launch.password).into(),
        });
        if pushed {
            self.child.set(Child::Screen);
        }
        pushed
    }
    /// finish(): pop this session.
    pub(in crate::app) fn finish(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    /// onGoHome().
    pub(in crate::app) fn go_home(&self) {
        if !self.app.go_home(0, false) {
            self.fail(STR_MEMORY_ERROR, b"");
        }
    }
    pub(in crate::app) fn now(&self) -> u32 {
        unsafe { (self.app.runtime.now_ms)() }
    }
    pub(in crate::app) fn translate(&self, id: u16) -> &'static CStr {
        // Translations are static and NUL-terminated.
        unsafe {
            let t = self.app.resources.translate_terminated(id).text();
            CStr::from_bytes_with_nul_unchecked(core::slice::from_raw_parts(t.data, t.len + 1))
        }
    }
    pub(in crate::app) fn app(&self) -> &'static App {
        self.app
    }
    fn log_error(&self, message: &[u8]) {
        self.log(1, b"CAT", message)
    }
    // LOG_ERR("RUI", "<prefix>%s", name.c_str())
    fn log_scene(&self, prefix: &[u8]) {
        let mut line = [0u8; 64];
        let mut w = Writer::new(&mut line);
        w.bytes(prefix);
        w.bytes(S::NAME);
        let n = w.at;
        self.log(1, b"RUI", &line[..n])
    }
    fn log_activity(&self, entering: bool) {
        if !crate::app::epub::logging::compiled(0) {
            return;
        }
        let mut line = [0u8; 64];
        let prefix: &[u8] = if entering {
            b"Entering activity: "
        } else {
            b"Exiting activity: "
        };
        let n = (prefix.len() + S::NAME.len()).min(line.len());
        line[..prefix.len()].copy_from_slice(prefix);
        line[prefix.len()..n].copy_from_slice(&S::NAME[..n - prefix.len()]);
        self.log(0, b"ACT", &line[..n])
    }

    /// CatalogActivity::onDownloadProgress, from the transfer callback.
    fn progress(&self, downloaded: usize, total: usize) {
        // mappedInput.update(true): poll with the Home action deferred.
        let app = self.app;
        let input = unsafe {
            app.poll_deferred();
            let mut input = Input::default();
            app.epub.input_snapshot(&mut input);
            input
        };
        let gesture = unsafe { (PHYSICAL.home_gesture)(super::super::home_action()) } != 0;
        let command = network::next(
            None,
            Event::Pump {
                back: input.released & BACK != 0,
                home: gesture,
            },
        );
        if command == Command::CancelForHome {
            self.home_after_cancel.set(true);
        }
        if matches!(command, Command::Cancel | Command::CancelForHome) {
            unsafe { ptr::write_volatile(self.cancel.get(), true) };
        }
        if input.touch_flags & xp_ui::model::TOUCH_RELEASED != 0 {
            // Reuse the published hit routing during the transfer pump.
            self.route(app, input, false);
        }
        let now = self.now();
        let redraw = self.model.with(|m| {
            network::next(
                Some(&mut m.state),
                Event::Progress {
                    downloaded: downloaded as u32,
                    total: total as u32,
                    now,
                },
            ) == Command::Redraw
        });
        if redraw {
            self.request(true)
        }
    }

    // CatalogUiActivity::loop after handleCustomInput.
    fn route(&self, app: &App, input: Input, long_probe: bool) {
        // consumeRejectedInput
        let (rejected, retry, consume) = self.model.with(|m| {
            if !m.gate.needs_input() {
                return (false, false, false);
            }
            let a = m.gate.input(&input);
            (m.gate.failed(), a.retry, a.consume)
        });
        if retry {
            app.request(false)
        }
        if rejected {
            let e = self.model.with(|m| {
                driver::update(
                    &mut m.state,
                    &m.gate,
                    None,
                    driver::Event::Rejected(input),
                    driver::Facts::default(),
                )
            });
            if e.action != driver::Action::None || e.invalidate {
                self.apply(app, e, input.held_ms);
            }
        }
        if consume {
            return;
        }
        if long_probe && self.model.with(|m| driver::long_touch(&m.state)) {
            let (mut x, mut y) = (0, 0);
            if unsafe { (app.epub.input_screen_point)(0, &mut x, &mut y) } != 0 {
                let e = self.update(driver::Event::LongTouch(x as i16, y as i16));
                if e.invalidate {
                    app.request(false)
                }
                self.apply(app, e, input.held_ms);
                return;
            }
        }
        // RustActivityAdapter::loop
        let due = self
            .model
            .with(|m| !m.gate.failed() && m.state.interest(input.now_ms).due(&input));
        if !due {
            return;
        }
        let e = self.update(driver::Event::Frame(input));
        if self.model.with(|m| m.gate.failed()) {
            app.request(false);
            return;
        }
        if e.invalidate {
            app.request(false)
        }
        self.apply(app, e, input.held_ms);
    }
    fn update(&self, event: driver::Event) -> driver::Delivery {
        let (count, search, pages) = {
            // listCount, hasSearch and pageLinks read screen data.
            let _visit = self.visit();
            let rows = unsafe { &*self.rows.get() };
            let state = self.model.with(|m| m.state);
            (rows.count(&state), rows.search(), rows.page_links(&state))
        };
        self.model.with(|m| {
            let facts = driver::Facts {
                count,
                search: search.into(),
                pages,
            };
            let ready = m.ready;
            driver::update(
                &mut m.state,
                &m.gate,
                ready.then_some(&m.hits),
                event,
                facts,
            )
        })
    }
    // CatalogUiActivity::applyRustEffect.
    fn apply(&self, app: &App, e: driver::Delivery, held_ms: u32) {
        match e.feedback {
            driver::Feedback::None => {}
            driver::Feedback::Tap => unsafe { (app.runtime.touch_feedback)(0) },
            driver::Feedback::LongTouch => unsafe { (app.runtime.touch_feedback)(1) },
            driver::Feedback::LongConfirm => unsafe {
                // mappedInput.wasLongPressed(Confirm, 1000) consumes the hold.
                // The raw table's callbacks take a query, not its context.
                #[cfg(not(feature = "app-test"))]
                let services = crate::app::epub::input_ports::mapped(&*(app.epub.input_sources)());
                #[cfg(feature = "app-test")]
                let services = *(app.epub.input_sources)();
                if let Some(button) = services.button {
                    button(
                        services.context,
                        xp_ui::model::CONFIRM,
                        xp_ui::reader::input::ButtonQuery::Long as u8,
                        1000,
                    );
                }
            },
        }
        match e.action {
            driver::Action::None | driver::Action::Scroll => {}
            driver::Action::Back => self.screen().back(self, held_ms),
            driver::Action::Activate => self.screen().activate(self, e.value),
            driver::Action::Search => self.launch_search(),
            driver::Action::Retry => {
                if self.check_wifi(true) {
                    self.screen().retry(self)
                }
            }
            driver::Action::CancelTransfer => unsafe {
                ptr::write_volatile(self.cancel.get(), true)
            },
            action => self.screen().effect(self, action, e.value),
        }
    }

    /// Render-task text lookup (CatalogActivity::catalogText and
    /// CatalogUiActivity::text). Caller holds the visit lock.
    fn text(&self, state: &State, h: u32) -> *const c_char {
        let rows = unsafe { &*self.rows.get() };
        if h < 0x8000_0000 {
            if h == 0 {
                return ptr::null();
            }
            let Some(row) = rows.row(state, ((h - 1) / 4) as u16) else {
                return ptr::null();
            };
            return match (h - 1) % 4 {
                0 => row.label,
                1 => row.subtitle,
                2 => row.value,
                _ => row.heading,
            };
        }
        if let Some(value) = rows.text(state, h) {
            return value;
        }
        let texts = self.texts();
        match h {
            handle::STATUS => texts.status.wire().data.cast(),
            handle::ERROR if texts.error.is_empty() => self.translate(STR_MEMORY_ERROR).as_ptr(),
            handle::ERROR => texts.error.wire().data.cast(),
            handle::BYTES => {
                format_bytes(&mut texts.bytes, state.progress);
                texts.bytes.as_ptr().cast()
            }
            handle::PAGE => {
                let (current, total) = rows.page_numbers(state);
                format_page(&mut texts.page, current, total);
                texts.page.as_ptr().cast()
            }
            handle::EMPTY => self.translate(STR_NO_ENTRIES).as_ptr(),
            handle::ERROR_TITLE => self.translate(STR_ERROR_MSG).as_ptr(),
            handle::TAP_TO_RETRY => self.translate(STR_TAP_TO_RETRY).as_ptr(),
            handle::DOWNLOADING => self.translate(STR_DOWNLOADING).as_ptr(),
            handle::CANCEL => self.translate(STR_CANCEL).as_ptr(),
            handle::URL_HINT => self.translate(STR_CALIBRE_URL_HINT).as_ptr(),
            _ => ptr::null(),
        }
    }
    fn footer(&self, state: &State) -> [abi::TerminatedText; 4] {
        let rows = unsafe { &*self.rows.get() };
        let labels = rows.footer(state).unwrap_or([
            Label::Id(STR_BACK),
            Label::Id(STR_SELECT),
            Label::Id(STR_DIR_UP),
            Label::Id(STR_DIR_DOWN),
        ]);
        labels.map(|label| match label {
            Label::Empty => abi::TerminatedText::from_cstr(c""),
            Label::Id(id) => unsafe { self.app.resources.translate_terminated(id) },
        })
    }
}

// "%u.%u MB" or "%u KB", as CatalogActivity::catalogText formats BYTES.
fn format_bytes(out: &mut [u8; 24], progress: u32) {
    let mut w = Writer::new(out);
    if progress >= 1024 * 1024 {
        w.number(progress >> 20);
        w.bytes(b".");
        w.number((progress >> 10) % 1024 * 10 / 1024);
        w.bytes(b" MB");
    } else {
        w.number(progress >> 10);
        w.bytes(b" KB");
    }
    w.finish();
}
// "%d/%d".
fn format_page(out: &mut [u8; 24], current: i32, total: i32) {
    let mut w = Writer::new(out);
    w.signed(current);
    w.bytes(b"/");
    w.signed(total);
    w.finish();
}
// "Download failed: %d".
fn format_failed(out: &mut [u8; 40], code: u32) -> usize {
    let mut w = Writer::new(out);
    w.bytes(b"Download failed: ");
    w.number(code);
    w.at
}
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
}
impl<'a> Writer<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self { out, at: 0 }
    }
    fn bytes(&mut self, b: &[u8]) {
        for &c in b {
            if self.at + 1 < self.out.len() {
                self.out[self.at] = c;
                self.at += 1;
            }
        }
    }
    fn number(&mut self, mut n: u32) {
        let mut digits = [0u8; 10];
        let mut i = digits.len();
        loop {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        let digits = digits;
        self.bytes(&digits[i..]);
    }
    fn signed(&mut self, n: i32) {
        if n < 0 {
            self.bytes(b"-");
        }
        self.number(n.unsigned_abs());
    }
    fn finish(&mut self) {
        let at = self.at.min(self.out.len() - 1);
        self.out[at] = 0;
    }
}

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl<S: Screen> super::super::ControlScreen for Shell<S> {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Catalog(S::UI_KIND)
    }
}

impl<S: Screen> Session for Shell<S> {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: S::APP_KIND,
            reader: 0,
            remote_input: 0,
            prevent_sleep: self.model.with(|m| m.state.awake()).into(),
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    fn enter(&self, app: &App) {
        self.log_activity(true);
        // CatalogUiActivity::onEnter
        self.model.with(|m| {
            m.ready = false;
            m.state.select(0, true);
        });
        let reserved = {
            let _visit = self.visit();
            self.reserve(self.capacity.get())
        };
        if !reserved {
            let held = 0;
            self.screen().back(self, held);
            return;
        }
        app.request(false);
        self.screen().enter(self);
    }
    fn input(&self, app: &App, input: Input) {
        if self.in_input.replace(true) {
            return;
        }
        if !self.screen().custom_input(self, &input) {
            self.route(app, input, true);
        }
        self.in_input.set(false);
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        paint::render(self)
    }
    fn exit(&self) {
        self.screen().exit(self);
        // CatalogUiActivity::onExit
        paint::forget(self);
        {
            let _visit = self.visit();
            self.model.with(|m| m.ready = false);
            unsafe { (*self.commands.get()).clear() };
        }
        self.log_activity(false);
        // CatalogActivity::onExit: a failed join may still have enabled the radio.
        let radio_on = unsafe { (PHYSICAL.wifi)(physical::WIFI_RADIO_ON) } != 0;
        if network::next(None, Event::Exit { radio_on }) == Command::DisconnectAndRestart {
            // WiFi.disconnect(false), delay(30), silentRestart().
            unsafe {
                let app = self.app;
                (app.epub.wifi_disconnect)(0);
                (app.runtime.delay_ms)(30);
                if (crate::app::epub::manual_sync::XP_READER_SYNC.prepare_home)() {
                    let r = app.resources;
                    r.popup_draw(r.translate(STR_LOADING_POPUP));
                    (app.epub.restart_reader)(crate::app::epub::abi::RestartPhase::Finish as u8);
                }
            }
        }
    }
    fn take_result(&self) -> ActivityResult {
        match self.result.take() {
            Some(cancelled) => ActivityResult::CatalogClosed(cancelled),
            None => ActivityResult::Closed,
        }
    }
    fn returned(&self, app: &App, result: ActivityResult) {
        let child = self.child.replace(Child::None);
        match (child, result) {
            (Child::Wifi, ActivityResult::SyncWifi(cancelled)) => {
                if network::next(None, Event::WifiResult { cancelled }) == Command::WifiCancelled {
                    self.screen().wifi_cancelled(self)
                } else {
                    self.screen().browse(self)
                }
            }
            (Child::Search, ActivityResult::Keyboard(r)) => {
                let text = r.as_ref().and_then(keyboard::Result::text);
                if self.transition(Event::SearchResult {
                    cancelled: text.is_none(),
                }) == Command::Search
                {
                    self.screen().search(self, text.unwrap_or_default())
                } else {
                    app.request(false)
                }
            }
            (Child::Screen, ActivityResult::Keyboard(r)) => {
                let text = r.as_ref().and_then(keyboard::Result::text);
                self.screen().returned(self, Returned::Keyboard(text))
            }
            (Child::Screen, result) => self.screen().returned(self, Returned::Other(result)),
            _ => {}
        }
    }
    fn failed_push(&self) {
        self.child.set(Child::None);
        self.screen().failed_push();
        self.fail(STR_MEMORY_ERROR, b"");
    }
}

#[allow(unused_imports)]
use {driver::Feedback as _, Published as _, BACK as _};

pub(in crate::app) unsafe fn update_window(region: xp_ui::scene::Rect) {
    physical::xp_native_catalog_window(region)
}
pub(in crate::app) fn font_heap() -> bool {
    unsafe { (PHYSICAL.heap)(0) >= 40000 && (PHYSICAL.heap)(1) >= 20000 }
}
pub(in crate::app) fn transfer_home() -> bool {
    unsafe { (PHYSICAL.home_gesture)(super::super::home_action()) != 0 }
}
