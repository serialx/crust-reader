#![allow(unsafe_code)]
//! Plugin Hub installer on the catalog shell: the Rust owner of
//! PluginHubInstallActivity. The plugin catalog pushes it without the
//! confirmation dialog, which is the only way firmware creates it.
use super::super::{abi, app, App};
use super::shell::{handle, Download, Row, Rows, Screen, Shell, Transfer};
use crate::app::catalog::plugin_physical::{Path, PHYSICAL};
use core::ffi::c_char;
use xp_core::i18n::ids::*;
use xp_ui::catalog::{driver, state::*};

const BASE_URL: &[u8] = b"https://pluginhub.crosspointreader.com/";
const DIR: &[u8] = b"/.crosspoint/plugins/pluginhub";
const MARKER: &[u8] = b"/.crosspoint/plugins/pluginhub/.installing";
const FILES: [&[u8]; 4] = [b"manifest.json", b"device.json", b"plugin.js", b"README.md"];
// PluginLocations::ROOTS[0].
const ROOT: &[u8] = b"/.crosspoint/plugins";
// The Hub's own text handle for the DONE title.
const INSTALLED: u32 = 0x8000_000d;

pub(in crate::app) struct Hub;

pub(in crate::app) struct HubRows {
    app: &'static App,
}

fn translated(app: &App, id: u16) -> *const c_char {
    unsafe { app.resources.translate_terminated(id).text().data.cast() }
}

impl Rows for HubRows {
    fn count(&self, _: &State) -> u16 {
        0
    }
    fn row(&self, _: &State, _: u16) -> Option<Row> {
        None
    }
    fn title(&self, _: &State) -> *const c_char {
        translated(self.app, STR_INSTALL_PLUGIN_HUB)
    }
    fn text(&self, state: &State, h: u32) -> Option<*const c_char> {
        match h {
            INSTALLED => Some(translated(self.app, STR_PLUGIN_HUB_INSTALLED)),
            handle::STATUS if state.mode == DONE => {
                Some(translated(self.app, STR_PLUGIN_HUB_INSTALLED_HINT))
            }
            _ => None,
        }
    }
}

/// Create the installer owner. None on allocation failure.
pub(in crate::app) fn create() -> Option<super::super::Owner> {
    Shell::create(Hub, HubRows { app: app()? })
}

#[no_mangle]
unsafe extern "C" fn xp_hub_replay(
    owner: *mut core::ffi::c_void,
    visit: crate::app::koreader_view::replay::Use,
    context: *mut core::ffi::c_void,
    rows: *mut core::ffi::c_void,
    repeat: bool,
) -> bool {
    crate::app::catalog::shell::paint::replay::<Hub>(owner, visit, context, rows, repeat)
}

impl Screen for Hub {
    const REPLAY: crate::app::koreader_view::replay::Replay = xp_hub_replay;
    type Rows = HubRows;
    const NAME: &'static [u8] = b"PluginHubInstall";
    // Not in the native kind table: OwnedLegacyActivity's UINT8_MAX.
    const APP_KIND: u8 = u8::MAX;
    const UI_KIND: u8 = HUB;

    fn enter(&mut self, shell: &Shell<Self>) {
        #[cfg(feature = "ui-oracle")]
        if let Some(case) = shell.staged() {
            if oracle::stage(shell, case) {
                return;
            }
        }
        if !shell.set_status_id(STR_CHECKING_WIFI) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        shell.set_mode(CHECK_WIFI);
        shell.request(false);
        if shell.check_wifi(false) {
            self.browse(shell);
        }
    }
    fn activate(&mut self, _: &Shell<Self>, _: i32) {}
    fn back(&mut self, shell: &Shell<Self>, _: u32) {
        shell.finish()
    }
    fn effect(&mut self, shell: &Shell<Self>, action: driver::Action, _: i32) {
        if action == driver::Action::Complete {
            shell.finish()
        }
    }
    fn browse(&mut self, shell: &Shell<Self>) {
        if !shell.begin_download(shell.translate(STR_INSTALL_PLUGIN_HUB).to_bytes()) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        shell.request_and_wait();
        let result = install(shell);
        if let Some(cancelled) = shell.finish_download(result, b"") {
            self.download_finished(shell, cancelled);
        }
    }
    fn download_finished(&mut self, shell: &Shell<Self>, cancelled: bool) {
        if cancelled {
            shell.finish();
            return;
        }
        shell.set_mode(DONE);
        shell.request(false);
    }
    fn wifi_cancelled(&mut self, shell: &Shell<Self>) {
        unsafe { (PHYSICAL.radio_off)() };
        shell.set_result(true);
        shell.finish();
    }
}

fn log(shell: &Shell<Hub>, parts: &[&[u8]]) {
    let mut line = [0u8; 96];
    let mut at = 0;
    for part in parts {
        for &c in *part {
            if at < line.len() {
                line[at] = c;
                at += 1;
            }
        }
    }
    shell.log(1, b"PHUB", &line[..at]);
}

fn install(shell: &Shell<Hub>) -> Download {
    let crosspoint = Path::new(&[b"/.crosspoint"]);
    let root = Path::new(&[ROOT]);
    if (!crosspoint.exists() && !crosspoint.mkdir()) || (!root.exists() && !root.mkdir()) {
        log(shell, &[b"Unable to create plugin root"]);
        return Download::FileError;
    }
    let dir = Path::new(&[DIR]);
    let existed = dir.exists();
    if !existed && !dir.mkdir() {
        log(shell, &[b"Unable to create ", DIR]);
        return Download::FileError;
    }
    let staged = |file: &[u8]| Path::new(&[DIR, b"/", file, b".new"]);
    let cleanup = || {
        for file in FILES {
            staged(file).remove();
        }
    };
    cleanup();
    for file in FILES {
        let url = Path::new(&[BASE_URL, file]);
        let result = shell.download(Transfer {
            url: url.bytes(),
            dest: staged(file).bytes(),
            user: b"",
            password: b"",
            headers: &[],
            post: None,
            disposition: None,
        });
        if result != Download::Ok {
            cleanup();
            if !existed {
                dir.rmdir();
            }
            return result;
        }
    }
    if !Path::new(&[MARKER]).write(b"installing") {
        cleanup();
        return Download::FileError;
    }
    for file in FILES {
        let dest = Path::new(&[DIR, b"/", file]);
        if !staged(file).replace(&dest) {
            log(shell, &[b"Install swap failed: ", dest.bytes()]);
            cleanup();
            return Download::FileError;
        }
    }
    if !Path::new(&[MARKER]).remove() {
        log(shell, &[b"Unable to clear install marker"]);
        return Download::FileError;
    }
    Download::Ok
}

#[cfg(feature = "ui-oracle")]
mod oracle {
    //! UiOracleEntry hub fixtures (uiOracleHubEnter), same case ids.
    use super::*;
    use crate::app::catalog::shell::oracle::{launch, Stage};

    const DOWNLOAD: u8 = 1;
    const DONE_CASE: u8 = 2;
    const ERROR_CASE: u8 = 3;
    const LOADING_CASE: u8 = 4;

    pub(super) fn stage(shell: &Shell<Hub>, case: u8) -> bool {
        let (mode, progress, total) = match case {
            DOWNLOAD => (DOWNLOADING, 1_572_864, 4_194_304),
            DONE_CASE => (DONE, 0, 0),
            ERROR_CASE => (ERROR, 0, 0),
            LOADING_CASE => (LOADING, 0, 0),
            _ => return false,
        };
        shell.stage(
            &Stage {
                mode,
                status: b"Install Plugin Hub",
                error: b"Download failed",
                progress,
                total,
            },
            |_, _| {},
        );
        true
    }

    /// UiOracleEntry: replace the current activity with a staged Hub.
    #[no_mangle]
    pub extern "C" fn xp_app_oracle_hub(case: u8) -> bool {
        app().is_some_and(|app| launch(Hub, HubRows { app }, case))
    }
}

#[allow(unused_imports)]
use abi as _;
