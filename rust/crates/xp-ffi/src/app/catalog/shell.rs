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
#![allow(dead_code, unused_variables)]

use super::super::{abi, keyboard, resources::Text, ActivityResult, Owner};
use core::ffi::{c_char, CStr};
use xp_ui::catalog::{driver, state::State};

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
    Text(*const c_char),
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
    fn prepare(&mut self, state: &State) {}
    /// rowAt.
    fn row(&self, state: &State, index: u16) -> Option<Row>;
    /// headerTitle, valid until the next `prepare`.
    fn title(&self, state: &State) -> *const c_char;
    /// catalogText override, including the truncation notice
    /// (XP_UI_CATALOG_TRUNCATION) and QR_URL. None falls back to the shell.
    fn text(&self, state: &State, handle: u32) -> Option<*const c_char> {
        None
    }
    /// footerLabels. None uses the shell default (Back, Select, Up, Down).
    fn footer(&self, state: &State) -> Option<Footer> {
        None
    }
    /// hasSearch. The header search button shows only in BROWSING.
    fn search(&self) -> bool {
        false
    }
    /// pageLinks mask: 1 first, 2 previous, 4 next, 8 last.
    fn page_links(&self, state: &State) -> u8 {
        0
    }
    /// pageNumbers (current, total) for the PAGE handle "%d/%d".
    fn page_numbers(&self, state: &State) -> (i32, i32) {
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
    fn exit(&mut self, shell: &Shell<Self>) {}
    /// activateIndex.
    fn activate(&mut self, shell: &Shell<Self>, index: i32);
    /// onBackButton with the held time of Back in ms.
    fn back(&mut self, shell: &Shell<Self>, held_ms: u32);
    /// Effects the shell does not own: PAGE (value 0..3), COMPLETE, REDRAW,
    /// POLL_AUTH, UNINSTALL, HUB_OPTION. SEARCH, RETRY and CANCEL_TRANSFER
    /// are handled by the shell.
    fn effect(&mut self, shell: &Shell<Self>, action: driver::Action, value: i32) {}
    /// startBrowse, after the Wi-Fi check.
    fn browse(&mut self, shell: &Shell<Self>);
    /// retryBrowse, after the Wi-Fi check with retry set.
    fn retry(&mut self, shell: &Shell<Self>) {
        self.browse(shell)
    }
    /// Keyboard prefill when search opens.
    fn search_prefill(&self, out: &mut Text) {}
    /// performSearch; called for every confirmed search, also when empty.
    fn search(&mut self, shell: &Shell<Self>, query: &[u8]) {}
    /// downloadFinished(cancelled) from `Shell::finish_download`.
    fn download_finished(&mut self, shell: &Shell<Self>, cancelled: bool) {}
    /// wifiSelectionCancelled. Default fails with STR_WIFI_CONN_FAILED.
    fn wifi_cancelled(&mut self, shell: &Shell<Self>) {
        shell.fail(xp_core::i18n::ids::STR_WIFI_CONN_FAILED, b"")
    }
    /// A child pushed by the screen returned.
    fn returned(&mut self, shell: &Shell<Self>, result: Returned<'_>) {}
    /// handleCustomInput: runs before list input each loop pass. Return true
    /// to consume the pass.
    fn custom_input(&mut self, shell: &Shell<Self>, input: &xp_ui::model::Input) -> bool {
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

/// The session object. Owns the screen, its rows, the catalog model and the
/// presentation. Methods are the protected CatalogActivity helpers.
pub(in crate::app) struct Shell<S: Screen> {
    screen: core::cell::UnsafeCell<S>,
    rows: core::cell::UnsafeCell<S::Rows>,
}

impl<S: Screen> Shell<S> {
    /// Allocate a session owner. None on allocation failure; nothing is
    /// pushed. The caller queues the transition.
    pub(in crate::app) fn create(screen: S, rows: S::Rows) -> Option<Owner> {
        unimplemented!()
    }

    /// Run `f` with the render-visible rows under the visit lock.
    pub(in crate::app) fn rows<R>(&self, f: impl FnOnce(&mut S::Rows, &mut State) -> R) -> R {
        unimplemented!()
    }
    /// Read the live model under the model lock.
    pub(in crate::app) fn state<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        unimplemented!()
    }
    /// setState.
    pub(in crate::app) fn set_mode(&self, mode: u8) {
        unimplemented!()
    }
    /// requestUpdate(immediate).
    pub(in crate::app) fn request(&self, immediate: bool) {
        unimplemented!()
    }
    /// fail(message, detail): ERROR with "message (detail)".
    pub(in crate::app) fn fail(&self, message: u16, detail: &[u8]) {
        unimplemented!()
    }
    /// beginLoading: LOADING with STR_LOADING, immediate redraw.
    pub(in crate::app) fn begin_loading(&self) {
        unimplemented!()
    }
    /// Status line text (STATUS handle). Safe while the loop is blocked.
    pub(in crate::app) fn set_status(&self, text: &[u8]) {
        unimplemented!()
    }
    pub(in crate::app) fn set_status_id(&self, id: u16) {
        unimplemented!()
    }
    /// Copy of the status line, to restore it after a sign-in.
    pub(in crate::app) fn status(&self, out: &mut Text) -> bool {
        unimplemented!()
    }
    /// checkAndConnectWifi(retry); calls Screen::browse or Screen::retry or
    /// pushes the Wi-Fi picker.
    pub(in crate::app) fn check_wifi(&self, retry: bool) {
        unimplemented!()
    }
    /// launchSearch with Screen::search_prefill.
    pub(in crate::app) fn launch_search(&self) {
        unimplemented!()
    }
    /// releaseEntries / closeRouting: no touch routing until the next
    /// render; `reset` also resets the selection.
    pub(in crate::app) fn close_routing(&self, reset: bool) {
        unimplemented!()
    }
    pub(in crate::app) fn select(&self, index: i32) {
        unimplemented!()
    }
    pub(in crate::app) fn selected(&self) -> i32 {
        unimplemented!()
    }
    /// Release the SD font caches under the render lock before a TLS fetch.
    pub(in crate::app) fn release_font_caches(&self) {
        unimplemented!()
    }
    /// beginDownload(title).
    pub(in crate::app) fn begin_download(&self, title: &[u8]) {
        unimplemented!()
    }
    /// downloadFile, with the heap floors and the progress and cancel pump.
    pub(in crate::app) fn download(&self, transfer: Transfer<'_>) -> Download {
        unimplemented!()
    }
    /// lastDownloadStatus of the last `download`.
    pub(in crate::app) fn last_status(&self) -> i32 {
        unimplemented!()
    }
    /// HttpDownloader::lastAnswerRedirected of the last `download`.
    pub(in crate::app) fn last_redirected(&self) -> bool {
        unimplemented!()
    }
    /// cancelDownload; stays set after the transfer returns.
    pub(in crate::app) fn cancel_requested(&self) -> bool {
        unimplemented!()
    }
    /// finishDownload(result, detail): Home, Screen::download_finished or
    /// fail with STR_DOWNLOAD_FAILED / STR_FETCH_FEED_FAILED.
    pub(in crate::app) fn finish_download(&self, result: Download, detail: &[u8]) {
        unimplemented!()
    }
    /// Push a screen-owned child; its result arrives in Screen::returned.
    pub(in crate::app) fn push(&self, child: Owner) -> bool {
        unimplemented!()
    }
    /// Push a screen-owned keyboard; Returned::Keyboard on return.
    pub(in crate::app) fn keyboard(&self, launch: &Keyboard<'_>) -> bool {
        unimplemented!()
    }
    /// finish(): pop this session.
    pub(in crate::app) fn finish(&self) {
        unimplemented!()
    }
    /// onGoHome().
    pub(in crate::app) fn go_home(&self) {
        unimplemented!()
    }
    pub(in crate::app) fn now(&self) -> u32 {
        unimplemented!()
    }
    pub(in crate::app) fn translate(&self, id: u16) -> &'static CStr {
        unimplemented!()
    }
}

#[allow(unused_imports)]
use {abi as _, keyboard as _};
