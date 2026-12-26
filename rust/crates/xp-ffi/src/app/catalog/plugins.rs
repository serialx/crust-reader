#![deny(unsafe_code)]
use super::super::alloc::vec::Vec;
use super::*;
use core::mem;

const REFUSED: i32 = -2;
/// MAX_README_BYTES: a README is setup notes, not a book.
pub const README_LIMIT: usize = 16 * 1024;

#[derive(Debug, PartialEq)]
pub enum Action {
    Stay,
    Refresh,
    Home,
    Finish,
    Picker,
    HubMenu,
    InstallHub,
    Catalog(usize),
    Readme(usize),
    Details(usize),
    Download(usize),
    List(usize),
    Lists,
    Start,
    CheckWifi,
    Fetch(i32),
    Authenticate,
    NoToken,
    // fetchBrowseResponse: an XML catalog without an item path.
    Invalid,
    // parseBrowseResponse failed.
    Parse,
    Error,
    // A step ran out of memory (STR_MEMORY_ERROR); native aborted there.
    Memory,
}

// L8 owns subscription parsing and token/config loading, grant and adoption.
// Bind these to xp_plugin_subscriptions, xp_plugin_picker and
// xp_plugin_catalog_credentials directly, never pluginhttp::authorize.
pub trait Catalog {
    fn remove_response(&mut self);
    fn discover(&mut self) -> (bool, bool);
    // Return the remembered folder's position in the newly sorted picker.
    fn refresh_subscriptions(&mut self) -> Option<usize>;
    fn open_session(&mut self, reuse: bool);
    fn release_session(&mut self);
    fn load_manifest(&mut self, index: usize) -> Option<Manifest>;
    fn reparse_response(&mut self) -> bool;
    fn item_count(&self) -> usize;
    fn item_id(&self, index: usize) -> &[u8];
    fn picker_row(&self, index: usize) -> Option<(u32, bool)>;
    #[cfg_attr(not(test), allow(dead_code))] // Host model; the device reads the README natively.
    fn readme(&mut self, index: usize, limit: usize) -> Option<(&[u8], Text)>;
    fn credentials(&mut self, previous: Option<i32>) -> Result<(), i32>;
    fn request_to_file(&mut self) -> i32;
    fn hide_prompt_and_save(&mut self);
    // An XML catalog without an item path (STR_PLUGIN_MANIFEST_INVALID).
    fn invalid(&self) -> bool {
        false
    }
}

pub struct Manifest {
    pub lists: usize,
    pub dynamic: bool,
    pub xml: bool,
    pub device_code: bool,
}

#[derive(Default)]
pub struct Plugins {
    prompt: bool,
    pub lists: usize,
    pub index_pending: bool,
    pub query: Text,
    pub xml_path: Text,
    history: Vec<Text>,
    details: Option<usize>,
}

impl Plugins {
    pub fn picker(&mut self, state: &mut State, host: &mut impl Catalog) {
        host.remove_response();
        let (installed, hidden) = host.discover();
        let restore = host.refresh_subscriptions();
        *self = Self {
            prompt: !installed && !hidden,
            ..Self::default()
        };
        state.page = 1;
        state.current_list = -1;
        state.plugin_flags &= !MORE;
        state.select(0, true);
        host.release_session();
        state.set_mode(PLUGIN_PICKER);
        if let Some(index) = restore {
            state.select(index as i32 + i32::from(self.prompt), false)
        }
    }
    pub fn pick(&self, host: &impl Catalog, row: usize) -> Action {
        let Some(index) = row.checked_sub(usize::from(self.prompt)) else {
            return Action::HubMenu;
        };
        match host
            .picker_row(index)
            .map(|(kind, readme)| crate::plugin::xp_plugin_picker(kind, readme))
        {
            Some(1) => Action::Catalog(index),
            Some(2) => Action::Readme(index),
            _ => Action::Stay,
        }
    }
    pub fn enter(&mut self, state: &mut State, host: &mut impl Catalog, index: usize) -> Action {
        if state.mode != PLUGIN_PICKER {
            return Action::Stay;
        }
        state.set_mode(CHECK_WIFI);
        state.select(0, true);
        host.open_session(true);
        let Some(manifest) = host.load_manifest(index) else {
            return Action::Error;
        };
        self.lists = manifest.lists;
        self.index_pending = manifest.dynamic;
        state.plugin_flags =
            (u8::from(manifest.xml) * XML) | (u8::from(manifest.device_code) * DEVICE_CODE);
        Action::CheckWifi
    }

    #[cfg(test)]
    pub fn readme(
        &self,
        host: &mut impl Catalog,
        index: usize,
        push_definition: impl FnOnce(&[u8], Text) -> bool,
    ) -> bool {
        host.readme(index, README_LIMIT)
            .filter(|(_, t)| !t.is_empty() && t.bytes().len() <= README_LIMIT)
            .is_some_and(|(title, text)| push_definition(title, text))
    }
    pub fn hub_option(&self, host: &mut impl Catalog, value: i32) -> Action {
        match value {
            0 => Action::InstallHub,
            1 => {
                host.hide_prompt_and_save();
                Action::Picker
            }
            _ => Action::Refresh,
        }
    }
    pub fn hub_return(&self, state: &mut State, cancelled: bool, back_held: bool) -> Action {
        state.ignore_back = u8::from(cancelled && back_held);
        Action::Picker
    }

    fn wants_lists(&self, state: &State) -> bool {
        self.lists != 0 && state.plugin_flags & XML == 0 && state.current_list < 0
    }
    pub fn start<H: Catalog>(
        &mut self,
        state: &mut State,
        host: &mut H,
        mut load_index: impl FnMut(&mut H) -> Result<usize, i32>,
    ) -> Action {
        if self.index_pending || self.wants_lists(state) {
            if let Err(status) = host.credentials(None) {
                return match status {
                    REFUSED => Action::Error,
                    _ if state.plugin_flags & DEVICE_CODE != 0 => Action::Authenticate,
                    _ => Action::NoToken,
                };
            }
        }
        if self.index_pending {
            let mut loaded = load_index(host);
            if let Err(status) = loaded {
                match host.credentials(Some(status)) {
                    Ok(()) => loaded = load_index(host),
                    Err(REFUSED) => return Action::Error,
                    Err(_) => {}
                }
            }
            match loaded {
                Ok(n) => self.lists = n,
                Err(401 | 403) => return Action::NoToken,
                Err(status) if status == REFUSED || self.lists == 0 => return Action::Error,
                Err(_) => {}
            }
            self.index_pending = false;
        }
        if !self.wants_lists(state) {
            return Action::Fetch(1);
        }
        if self.lists == 1 {
            return Action::List(0);
        }
        state.page = 1;
        state.plugin_flags &= !MORE;
        state.select(0, true);
        state.set_mode(LIST_PICKER);
        Action::Lists
    }
    pub fn notice(
        &self,
        state: &mut State,
        index: usize,
        accepted: bool,
        save_marker: impl FnOnce() -> bool,
    ) -> Action {
        if index >= self.lists {
            return Action::Stay;
        }
        if !accepted {
            return if self.lists == 1 {
                Action::Picker
            } else {
                Action::Stay
            };
        }
        // A failed notice marker is logged but still opens the selected list.
        let _ = save_marker();
        state.current_list = index as i32;
        Action::Start
    }
    pub fn fetch(&self, host: &mut impl Catalog) -> Result<(), Action> {
        if let Err(status) = host.credentials(None) {
            return Err(if status == REFUSED {
                Action::Error
            } else {
                Action::NoToken
            });
        }
        if host.invalid() {
            return Err(Action::Invalid);
        }
        let mut status = host.request_to_file();
        match host.credentials(Some(status)) {
            Ok(()) => status = host.request_to_file(),
            Err(REFUSED) => status = REFUSED,
            Err(_) => {}
        }
        if (200..300).contains(&status) {
            return Ok(());
        }
        if status != REFUSED {
            host.remove_response()
        }
        Err(if matches!(status, 401 | 403) {
            Action::NoToken
        } else {
            Action::Error
        })
    }

    pub fn search(&mut self, state: &mut State, query: &[u8]) -> Action {
        if query.is_empty() {
            return Action::Refresh;
        }
        if self.query.assign(query).is_err() {
            return Action::Memory;
        }
        state.current_list = -1;
        state.select(0, true);
        Action::Fetch(1)
    }
    pub fn directory(&mut self, state: &State, path: Text) -> Action {
        if self.history.try_reserve(1).is_err() {
            return Action::Memory;
        }
        self.history.push(mem::replace(&mut self.xml_path, path));
        Action::Fetch(state.page)
    }
    pub fn back(&mut self, state: &mut State, root: bool) -> Action {
        match state.mode {
            ERROR | CHECK_WIFI | LOADING | NO_TOKEN => Action::Picker,
            PLUGIN_PICKER if root => Action::Home,
            PLUGIN_PICKER => Action::Finish,
            _ if !self.query.is_empty() => {
                self.query.clear();
                if self.lists == 1 {
                    state.current_list = 0
                }
                Action::Start
            }
            _ if state.plugin_flags & XML != 0 && !self.history.is_empty() => {
                self.xml_path = self.history.pop().unwrap();
                Action::Fetch(state.page)
            }
            BROWSING if state.current_list >= 0 && self.lists > 1 => {
                state.current_list = -1;
                Action::Start
            }
            _ => Action::Picker,
        }
    }
    // Called after the selected item has released its download buffers.
    // Reuse the existing response on SD. Only a unique ID can move focus.
    pub fn after_download(
        &self,
        state: &mut State,
        host: &mut impl Catalog,
        success: bool,
        id: &[u8],
    ) -> bool {
        host.release_session();
        if !host.reparse_response() {
            return false;
        }
        if success && !id.is_empty() {
            let mut rows = (0..host.item_count()).filter(|&i| host.item_id(i) == id);
            if let (Some(i), None) = (rows.next(), rows.next()) {
                // prevRowVisible is false while the download is still completing.
                let previous =
                    state.mode == BROWSING && state.plugin_flags & XML == 0 && state.page > 1;
                state.select(i as i32 + i32::from(previous), false);
            }
        }
        host.open_session(false);
        true
    }
    pub fn details(&mut self, index: usize, count: usize, push: impl FnOnce() -> bool) -> bool {
        if self.details.is_some() || index >= count || !push() {
            return false;
        }
        self.details = Some(index);
        true
    }
    /// The plugin to download after its details close.
    pub fn returned(&mut self, cancelled: bool, count: usize) -> Option<usize> {
        self.details.take().filter(|&i| !cancelled && i < count)
    }
    pub fn exit(&mut self, host: &mut impl Catalog) {
        host.release_session();
        host.remove_response();
    }
}

// The host model of the Hub; the device runs catalog::hub.
/// The picker pushes Hub without the optional confirmation. Only a cancelled
/// Wi-Fi selection returns a cancelled child result to the parent.
#[cfg(test)]
#[derive(Debug, PartialEq)]
pub enum HubStep {
    Shared(xp_ui::catalog::network::Command),
    PaintBeforeInstall,
    Redraw,
    Error(u16),
    Finish,
    DisconnectAndCancel,
    Home,
}

#[cfg(test)]
pub fn hub_step(state: &mut State, command: xp_ui::catalog::network::Command) -> HubStep {
    use xp_core::i18n::ids::*;
    use xp_ui::catalog::network::{self, Command, Event};
    match command {
        Command::Browse | Command::Retry => {
            network::next(Some(state), Event::BeginDownload);
            HubStep::PaintBeforeInstall
        }
        Command::WifiCancelled => HubStep::DisconnectAndCancel,
        Command::Home => HubStep::Home,
        Command::Cancelled => HubStep::Finish,
        Command::Complete => {
            state.set_mode(DONE);
            HubStep::Redraw
        }
        Command::MemoryError => hub_error(state, STR_MEMORY_ERROR),
        Command::RequestTooLarge => hub_error(state, STR_FETCH_FEED_FAILED),
        Command::DownloadFailed => hub_error(state, STR_DOWNLOAD_FAILED),
        other => HubStep::Shared(other),
    }
}

#[cfg(test)]
fn hub_error(state: &mut State, message: u16) -> HubStep {
    state.set_mode(ERROR);
    HubStep::Error(message)
}

#[cfg(test)]
const FILES: [&str; 4] = ["manifest.json", "device.json", "plugin.js", "README.md"];
#[cfg(test)]
pub trait Hub {
    type Failure;
    fn prepare_directories(&mut self) -> Result<bool, Self::Failure>;
    fn remove_staged(&mut self, file: &str);
    fn download(&mut self, file: &str) -> Result<(), Self::Failure>;
    fn remove_directory(&mut self);
    fn marker(&mut self, write: bool) -> Result<(), Self::Failure>;
    fn replace(&mut self, file: &str) -> Result<(), Self::Failure>;
}

#[cfg(test)]
pub fn install<H: Hub>(io: &mut H) -> Result<(), H::Failure> {
    let existed = io.prepare_directories()?;
    let cleanup = |io: &mut H| {
        for file in FILES {
            io.remove_staged(file)
        }
    };
    cleanup(io);
    for file in FILES {
        if let Err(error) = io.download(file) {
            cleanup(io);
            if !existed {
                io.remove_directory()
            }
            return Err(error);
        }
    }
    let swap = io
        .marker(true)
        .and_then(|_| FILES.into_iter().try_for_each(|file| io.replace(file)));
    if swap.is_err() {
        cleanup(io)
    }
    swap?;
    io.marker(false)
}

mod binding;
#[cfg(not(feature = "app-test"))]
pub(in crate::app) use binding::create;
