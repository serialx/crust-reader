//! The plugin catalog on the catalog shell: the Rust owner of what
//! PluginCatalogActivity did. Each step follows the native function named in
//! its comment.
//!
//! The binding and the model stay on the loop task. The render task reads
//! only `View`: copies of the visible rows and texts, swapped in under the
//! visit lock together with the state they belong to. Network and SD work
//! runs on a copy of the state (`Draft`); only the fields it changed are
//! written back, so render-side list feedback is kept.
use super::device::{self, Device};
use super::picker::Removal;
use super::view::Label as Cell;
use super::*;
use crate::app::catalog::plugin_physical::{ReadmeStorage, PHYSICAL};
use crate::app::catalog::shell::{
    handle, Download, Footer, Label, Returned, Row, Rows, Screen, Shell,
};
use crate::app::catalog::Return;
use crate::app::{abi, app, dialog, ActivityResult, App, Owner};
use core::{
    ffi::{c_char, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::catalog::{driver, state::*};

// catalogText handles of PluginCatalogActivity.
const DONE_TITLE: u32 = 0x8000_000d;
const NOT_SIGNED_IN: u32 = 0x8000_000e;
const USER_CODE: u32 = 0x8000_0015;
const WAITING: u32 = 0x8000_0016;
const HUB_TITLE: u32 = 0x8000_0018;
const HUB_INSTALL: u32 = 0x8000_0019;
const HUB_HIDE: u32 = 0x8000_001a;
const HUB_CANCEL: u32 = 0x8000_001b;

const EVENT_LABELS: [u16; 5] = [
    STR_EVENT_BOOK_OPEN,
    STR_EVENT_BOOK_CLOSE,
    STR_EVENT_READING_SESSION,
    STR_EVENT_DOWNLOAD,
    STR_EVENT_SLEEP,
];

/// tr(id) in the current UI language.
fn tr(app: &App, id: u16) -> *const c_char {
    unsafe { xp_core::i18n::get((app.resources.language)(), id) }
}
fn tr_bytes(app: &App, id: u16) -> &'static [u8] {
    unsafe { CStr::from_ptr(tr(app, id)) }.to_bytes()
}

/// One row text: none, a translation, or an offset into the group arena.
#[derive(Clone, Copy)]
enum Slot {
    None,
    Id(u16),
    At(u32),
}
#[derive(Clone, Copy)]
struct Cells {
    label: Slot,
    subtitle: Slot,
    value: Slot,
    directory: bool,
}
/// The rows of one mode, with their NUL-terminated texts in one arena.
#[derive(Default)]
struct Group {
    bytes: Vec<u8>,
    rows: Vec<Cells>,
}
impl Group {
    /// Copy one text; parts end at an inner NUL, as c_str() does.
    fn push(&mut self, parts: &[&[u8]]) -> Option<Slot> {
        let start = self.bytes.len();
        let at = u32::try_from(start).ok()?;
        for part in parts {
            let part = &part[..part.iter().position(|&b| b == 0).unwrap_or(part.len())];
            self.bytes.try_reserve(part.len() + 1).ok()?;
            self.bytes.extend_from_slice(part);
        }
        if self.bytes.len() == start {
            return Some(Slot::None);
        }
        self.bytes.push(0);
        Some(Slot::At(at))
    }
    fn c(&self, app: &App, slot: Slot) -> *const c_char {
        match slot {
            Slot::None => ptr::null(),
            Slot::Id(id) => tr(app, id),
            Slot::At(at) => self.bytes[at as usize..].as_ptr().cast(),
        }
    }
    fn text(&self, slot: Slot) -> &[u8] {
        match slot {
            Slot::At(at) => {
                let s = &self.bytes[at as usize..];
                &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
            }
            _ => b"",
        }
    }
}

/// Render-visible rows and texts. Read under the visit lock with the
/// painted state.
pub(in crate::app) struct View {
    app: &'static App,
    picker: Group,
    lists: Group,
    items: Group,
    // catalogTitle; empty is STR_PLUGINS.
    catalog: Text,
    // searchQuery; empty when no search is active.
    query: Text,
    details: bool,
    search: bool,
    auth_url: Text,
    auth_code: Text,
    // renderedTitle, rebuilt by prepare.
    heading: Text,
    heading_failed: bool,
}

fn previous(s: &State) -> bool {
    s.mode == BROWSING && s.plugin_flags & XML == 0 && s.page > 1
}
fn next(s: &State) -> bool {
    s.mode == BROWSING && s.plugin_flags & (XML | MORE) == MORE
}
fn c_text(t: &Text) -> *const c_char {
    if t.is_empty() {
        c"".as_ptr()
    } else {
        t.bytes().as_ptr().cast()
    }
}

impl View {
    fn new(app: &'static App) -> Self {
        Self {
            app,
            picker: Group::default(),
            lists: Group::default(),
            items: Group::default(),
            catalog: Text::default(),
            query: Text::default(),
            details: false,
            search: false,
            auth_url: Text::default(),
            auth_code: Text::default(),
            heading: Text::default(),
            heading_failed: false,
        }
    }
    fn catalog_title(&self) -> &[u8] {
        if self.catalog.is_empty() {
            tr_bytes(self.app, STR_PLUGINS)
        } else {
            self.catalog.bytes()
        }
    }
}

impl Rows for View {
    /// rowCount.
    fn count(&self, s: &State) -> u16 {
        let n = match s.mode {
            PLUGIN_PICKER => self.picker.rows.len(),
            LIST_PICKER => self.lists.rows.len(),
            BROWSING => self.items.rows.len() + usize::from(previous(s)) + usize::from(next(s)),
            _ => 0,
        };
        n.min(usize::from(u16::MAX)) as u16
    }
    /// prepareRows: browsingHeaderLabel in the list modes, else catalogTitle.
    fn prepare(&mut self, s: &State) {
        if s.mode == ERROR {
            // The error screen can borrow the catalog title directly.
            return;
        }
        let list = matches!(s.mode, BROWSING | LIST_PICKER);
        let mut digits = [0u8; 12];
        let mut at = digits.len();
        if s.mode == BROWSING && s.page > 1 {
            // snprintf(" %d", page)
            let mut n = s.page as u32;
            while n > 0 {
                at -= 1;
                digits[at] = b'0' + (n % 10) as u8;
                n /= 10;
            }
            at -= 1;
            digits[at] = b' ';
        }
        let suffix = &digits[at..];
        let mut heading = core::mem::take(&mut self.heading);
        let result = if !list {
            heading.assign(self.catalog_title())
        } else if !self.query.is_empty() {
            heading.assign_parts(&[
                tr_bytes(self.app, STR_SEARCH),
                b": ",
                self.query.bytes(),
                suffix,
            ])
        } else {
            let title = usize::try_from(s.current_list)
                .ok()
                .filter(|_| s.mode == BROWSING)
                .and_then(|i| self.lists.rows.get(i))
                .map(|r| self.lists.text(r.label));
            heading.assign_parts(&[title.unwrap_or(self.catalog_title()), suffix])
        };
        self.heading_failed = result.is_err();
        self.heading = heading;
    }
    /// rowAt.
    fn row(&self, s: &State, index: u16) -> Option<Row> {
        if index >= self.count(s) {
            return None;
        }
        let app = self.app;
        let mut index = usize::from(index);
        let page = |label: u16, value: &'static CStr| Row {
            label: tr(app, label),
            subtitle: ptr::null(),
            value: value.as_ptr(),
            heading: ptr::null(),
        };
        let (group, cells) = match s.mode {
            PLUGIN_PICKER => (&self.picker, *self.picker.rows.get(index)?),
            LIST_PICKER => (&self.lists, *self.lists.rows.get(index)?),
            _ => {
                if previous(s) {
                    if index == 0 {
                        return Some(page(STR_PREV_PAGE, c"<"));
                    }
                    index -= 1;
                }
                if index == self.items.rows.len() {
                    return Some(page(STR_NEXT_PAGE, c">"));
                }
                (&self.items, *self.items.rows.get(index)?)
            }
        };
        Some(Row {
            label: group.c(app, cells.label),
            subtitle: group.c(app, cells.subtitle),
            value: group.c(app, cells.value),
            heading: ptr::null(),
        })
    }
    fn title(&self, state: &State) -> *const c_char {
        if state.mode == ERROR {
            return if self.catalog.is_empty() {
                tr(self.app, STR_PLUGINS)
            } else {
                c_text(&self.catalog)
            };
        }
        if self.heading_failed {
            return tr(self.app, STR_MEMORY_ERROR);
        }
        c_text(&self.heading)
    }
    /// catalogText.
    fn text(&self, s: &State, h: u32) -> Option<*const c_char> {
        let app = self.app;
        Some(match h {
            handle::EMPTY if s.mode == PLUGIN_PICKER => tr(app, STR_NO_PLUGINS_INSTALLED),
            handle::EMPTY => tr(app, STR_NO_ENTRIES),
            DONE_TITLE => tr(app, STR_DOWNLOAD_COMPLETE),
            NOT_SIGNED_IN if s.plugin_flags & DEVICE_CODE != 0 => tr(app, STR_PLUGIN_SIGN_IN_HINT),
            NOT_SIGNED_IN => tr(app, STR_PLUGIN_NOT_SIGNED_IN),
            handle::QR_URL => c_text(&self.auth_url),
            USER_CODE => c_text(&self.auth_code),
            WAITING => tr(app, STR_PLUGIN_AUTH_WAITING),
            HUB_TITLE => tr(app, STR_PLUGIN_HUB),
            HUB_INSTALL => tr(app, STR_INSTALL),
            HUB_HIDE => tr(app, STR_HIDE),
            HUB_CANCEL => tr(app, STR_CANCEL),
            _ => return None,
        })
    }
    /// footerLabels; the popup keeps the shell labels.
    fn footer(&self, s: &State) -> Option<Footer> {
        if s.popup != 0 {
            return None;
        }
        let mut labels = [Some(STR_BACK), None, None, None];
        match s.mode {
            PLUGIN_PICKER | LIST_PICKER | BROWSING => {
                let count = self.count(s);
                let item = usize::try_from(s.list.selected - i32::from(previous(s)))
                    .ok()
                    .and_then(|i| self.items.rows.get(i));
                labels[1] = match item {
                    _ if count == 0 => None,
                    _ if s.mode != BROWSING => Some(STR_OPEN),
                    Some(cells) if cells.directory => Some(STR_OPEN),
                    Some(_) if self.details => Some(STR_DETAILS),
                    _ => Some(STR_FETCH),
                };
                if count > 1 {
                    labels[2] = Some(STR_DIR_UP);
                    labels[3] = Some(STR_DIR_DOWN);
                }
                if s.mode == BROWSING && self.search && s.list.selected == 0 {
                    labels[2] = Some(STR_SEARCH);
                }
            }
            NO_TOKEN if s.plugin_flags & DEVICE_CODE != 0 => labels[1] = Some(STR_PLUGIN_SIGN_IN),
            NO_TOKEN | ERROR => labels[1] = Some(STR_RETRY),
            DOWNLOADING => labels[0] = Some(STR_CANCEL),
            _ => {}
        }
        Some(labels.map(|l| l.map_or(Label::Empty, Label::Id)))
    }
    fn search(&self) -> bool {
        self.search
    }
}

/// A copy of the model state for work outside the visit lock, with the
/// fields the merge compares as they were when it was taken.
struct Draft {
    before: Marks,
    state: State,
}
#[derive(Clone, Copy)]
struct Marks {
    mode: u8,
    page: i32,
    current_list: i32,
    auth_next_poll_ms: u32,
    plugin_flags: u8,
    popup: u8,
    ignore_back: u8,
    revision: u32,
}
impl Marks {
    fn of(s: &State) -> Self {
        Self {
            mode: s.mode,
            page: s.page,
            current_list: s.current_list,
            auth_next_poll_ms: s.auth_next_poll_ms,
            plugin_flags: s.plugin_flags,
            popup: s.popup,
            ignore_back: s.ignore_back,
            revision: s.list.navigation_revision,
        }
    }
}
// select(_, true) clears drawn_count; select(_, false) keeps it.
const UNTOUCHED: i32 = i32::MIN;
impl Draft {
    fn new(shell: &Shell<Catalog>) -> Self {
        let mut state = shell.state(|s| *s);
        state.list.drawn_count = UNTOUCHED;
        Self {
            before: Marks::of(&state),
            state,
        }
    }
    /// Write back the fields the work changed (ModelLock stores).
    fn merge(&self, live: &mut State) {
        let (b, a) = (&self.before, &self.state);
        if a.mode != b.mode {
            live.set_mode(a.mode);
        }
        macro_rules! copy {
            ($($f:ident),*) => {$(if a.$f != b.$f { live.$f = a.$f; })*};
        }
        copy!(
            page,
            current_list,
            auth_next_poll_ms,
            plugin_flags,
            popup,
            ignore_back
        );
        if a.list.drawn_count != UNTOUCHED {
            live.list = a.list;
        } else if a.list.navigation_revision != b.revision {
            live.list.selected = a.list.selected;
            live.list.follow = a.list.follow;
            live.list.navigation_revision = a.list.navigation_revision;
        }
    }
}

/// The child the catalog waits on.
enum Pending {
    None,
    Hub,
    Notice(usize),
    Removal(Removal),
    Details,
}

pub(in crate::app) struct Catalog {
    host: Binding<'static, Device<Catalog>>,
    visit: Plugins,
    challenge: Option<Challenge>,
    pending: Pending,
}

/// Create the catalog owner (ActivityManager XP_APP_PLUGINS, root mode). Out of
/// line so the catalog's construction frame is not part of every App::create.
#[inline(never)]
pub(in crate::app) fn create() -> Option<Owner> {
    let app = app()?;
    Shell::create(Catalog::new(), View::new(app))
}

// Row groups a publish rebuilds.
const PICKER: u8 = 1;
const LISTS: u8 = 2;
const ITEMS: u8 = 4;

/// "Receives: a, b" as enterPluginPicker builds it in char[192].
fn events_line(app: &App, mask: u8, out: &mut Vec<u8>) -> Option<()> {
    let mut events = Vec::new();
    for (i, id) in EVENT_LABELS.iter().enumerate() {
        if mask & (1 << i) == 0 {
            continue;
        }
        let label = tr_bytes(app, *id);
        events.try_reserve(label.len() + 2).ok()?;
        if !events.is_empty() {
            events.extend_from_slice(b", ");
        }
        events.extend_from_slice(label);
    }
    let mut line = [0u8; 191];
    let n = format(
        tr_bytes(app, STR_PLUGIN_RECEIVES_EVENTS),
        &events,
        &mut line,
    );
    out.try_reserve_exact(n).ok()?;
    out.extend_from_slice(&line[..n]);
    Some(())
}

/// snprintf(out, sizeof out + 1, template, value) for one %s.
fn format(template: &[u8], value: &[u8], out: &mut [u8]) -> usize {
    let mut n = 0;
    let mut put = |bytes: &[u8], n: &mut usize| {
        for &b in bytes {
            if *n < out.len() {
                out[*n] = b;
                *n += 1;
            }
        }
    };
    match template.windows(2).position(|w| w == b"%s") {
        Some(at) => {
            put(&template[..at], &mut n);
            put(value, &mut n);
            put(&template[at + 2..], &mut n);
        }
        None => put(template, &mut n),
    }
    n
}

// The branches that do not download are #[inline(never)]. Inlined, their
// locals (the uninstall prompt, the Details launch) would sit in the
// Shell::apply and run frames under every book transfer.
impl Catalog {
    fn new() -> Self {
        Self {
            host: Binding::new(Device::new(ptr::null()), device::identity()),
            visit: Plugins::default(),
            challenge: None,
            pending: Pending::None,
        }
    }

    /// Copy the rows of one mode for the render task.
    fn group(&self, app: &App, mode: u8) -> Option<Group> {
        let mut s = State::new(PLUGINS, -1, 0);
        s.set_mode(mode);
        let count = self.host.count(&self.visit, &s);
        let mut g = Group::default();
        g.rows.try_reserve_exact(count).ok()?;
        for i in 0..count {
            let row = self.host.row(&self.visit, &s, i)?;
            let mut cell = |label: Option<Cell>| -> Option<Slot> {
                Some(match label {
                    None => Slot::None,
                    Some(Cell::Key(id)) => Slot::Id(id),
                    Some(Cell::Literal(b) | Cell::Search(b)) => g.push(&[b])?,
                    Some(Cell::Version(v)) => g.push(&[b"v", v])?,
                    Some(Cell::Events(mask, description)) => {
                        let mut line = Vec::new();
                        events_line(app, mask, &mut line)?;
                        if description.is_empty() {
                            g.push(&[&line])?
                        } else {
                            g.push(&[&line, b". ", description])?
                        }
                    }
                })
            };
            let label = cell(Some(row.label))?;
            let subtitle = cell(row.subtitle)?;
            let value = cell(row.value)?;
            let directory = mode == BROWSING && self.host.rows.get(i).is_some_and(|r| r.directory);
            g.rows.push(Cells {
                label,
                subtitle,
                value,
                directory,
            });
        }
        Some(g)
    }

    /// Copy the changed row groups and texts, then swap them in with the
    /// draft under the visit lock. The old copies are freed after the lock.
    fn publish(&mut self, shell: &Shell<Self>, draft: Option<&Draft>, what: u8) -> bool {
        let app = shell.app();
        let mut groups = [
            (PICKER, PLUGIN_PICKER),
            (LISTS, LIST_PICKER),
            (ITEMS, BROWSING),
        ]
        .map(|(bit, mode)| (what & bit != 0).then(|| self.group(app, mode)));
        if groups.iter().any(|g| matches!(g, Some(None))) {
            return false;
        }
        let catalog = self
            .host
            .active
            .and_then(|i| self.host.entries.get(i))
            .map_or(&[][..], |e| e.title.as_slice());
        let (Ok(mut catalog), Ok(mut query)) =
            (Text::copy(catalog), Text::copy(self.visit.query.bytes()))
        else {
            return false;
        };
        let (mut url, mut code) = (Text::default(), Text::default());
        if let Some(c) = &self.challenge {
            if url.assign(&c.verify).is_err() || code.assign(&c.user).is_err() {
                return false;
            }
        }
        let details = self.host.has_details();
        let search = self
            .host
            .doc
            .as_ref()
            .is_some_and(|d| !d.xml && (!d.search.url.is_empty() || !d.search.body.is_empty()));
        shell.rows(|view, state| {
            let [picker, lists, items] = &mut groups;
            for (slot, new) in [
                (&mut view.picker, picker),
                (&mut view.lists, lists),
                (&mut view.items, items),
            ] {
                if let Some(Some(new)) = new {
                    core::mem::swap(slot, new);
                }
            }
            core::mem::swap(&mut view.catalog, &mut catalog);
            core::mem::swap(&mut view.query, &mut query);
            core::mem::swap(&mut view.auth_url, &mut url);
            core::mem::swap(&mut view.auth_code, &mut code);
            view.details = details;
            view.search = search;
            if let Some(draft) = draft {
                draft.merge(state);
            }
        });
        true
    }

    /// Publish; when the step ran out of memory or there is no memory for
    /// the copies, keep the state change and fail with STR_MEMORY_ERROR.
    fn show(&mut self, shell: &Shell<Self>, draft: Option<&Draft>, what: u8) -> bool {
        if !self.host.take_memory() && self.publish(shell, draft, what) {
            return true;
        }
        if let Some(draft) = draft {
            shell.rows(|_, state| draft.merge(state));
        }
        shell.fail(STR_MEMORY_ERROR, b"");
        false
    }
    /// A status line that could not be copied: STR_MEMORY_ERROR.
    fn copied(shell: &Shell<Self>, copied: bool) -> bool {
        if !copied {
            shell.fail(STR_MEMORY_ERROR, b"");
        }
        copied
    }
    fn merge(shell: &Shell<Self>, draft: &Draft) {
        shell.rows(|_, state| draft.merge(state));
    }

    /// enterPluginPicker.
    #[inline(never)]
    fn picker(&mut self, shell: &Shell<Self>) {
        let mut draft = Draft::new(shell);
        self.visit.picker(&mut draft.state, &mut self.host);
        self.challenge = None;
        shell.close_routing(false);
        if self.show(shell, Some(&draft), PICKER | LISTS | ITEMS) {
            shell.request(false);
        }
    }

    /// Run one model action; the memory error when the step that chose it
    /// ran out of memory.
    fn run(&mut self, shell: &Shell<Self>, action: Action) {
        match self.host.settle(action) {
            Action::Stay => {}
            Action::Refresh => shell.request(false),
            Action::Home => shell.go_home(),
            Action::Finish => shell.finish(),
            Action::Picker => self.picker(shell),
            Action::HubMenu => {
                shell.close_routing(false);
                shell.request(false);
            }
            Action::InstallHub => {
                self.install_hub(shell);
            }
            Action::Catalog(i) => self.enter_catalog(shell, i),
            Action::Readme(i) => self.readme(shell, i),
            Action::Details(i) => self.details(shell, i),
            Action::Download(i) => self.download(shell, i),
            Action::List(i) => self.open_list(shell, i),
            Action::Lists => {
                // startBrowse: the list picker drops the item rows.
                shell.close_routing(false);
                if self.show(shell, None, LISTS | ITEMS) {
                    shell.request(false);
                }
            }
            Action::Start => self.start(shell),
            Action::CheckWifi => {
                shell.request(false);
                shell.check_wifi(false);
            }
            Action::Fetch(page) => {
                if Self::copied(shell, shell.begin_loading()) {
                    self.fetch_page(shell, page);
                }
            }
            Action::Authenticate => self.begin_auth(shell),
            Action::NoToken => {
                shell.set_mode(NO_TOKEN);
                shell.request(false);
            }
            Action::Invalid => shell.fail(STR_PLUGIN_MANIFEST_INVALID, b""),
            Action::Parse => shell.fail(STR_PARSE_FEED_FAILED, b""),
            Action::Error => shell.fail(STR_FETCH_FEED_FAILED, b""),
            Action::Memory => shell.fail(STR_MEMORY_ERROR, b""),
        }
    }

    /// enterCatalog.
    #[inline(never)]
    fn enter_catalog(&mut self, shell: &Shell<Self>, index: usize) {
        if !Self::copied(shell, shell.set_status_id(STR_CHECKING_WIFI)) {
            return;
        }
        let mut draft = Draft::new(shell);
        let action = self.visit.enter(&mut draft.state, &mut self.host, index);
        shell.close_routing(false);
        if !self.show(shell, Some(&draft), LISTS | ITEMS) {
            return;
        }
        match action {
            Action::Error => shell.fail(STR_PLUGIN_MANIFEST_INVALID, b""),
            other => self.run(shell, other),
        }
    }

    /// startBrowse.
    #[inline(never)]
    fn start(&mut self, shell: &Shell<Self>) {
        let mut draft = Draft::new(shell);
        let action = self
            .visit
            .start(&mut draft.state, &mut self.host, Binding::index);
        // A loaded list index changes the list picker rows.
        if self.show(shell, Some(&draft), LISTS) {
            self.run(shell, action)
        }
    }

    /// fetchPage: the request without the visit lock, then the parse.
    #[inline(never)]
    fn fetch_page(&mut self, shell: &Shell<Self>, page: i32) {
        if shell.state(|s| s.plugin_flags & XML == 0) {
            shell.rows(|_, state| state.page = page);
        }
        let mut draft = Draft::new(shell);
        match self.host.fetch(&mut self.visit, &mut draft.state) {
            Ok(()) => {
                draft.state.select(0, true);
                draft.state.set_mode(BROWSING);
                shell.close_routing(false);
                if self.show(shell, Some(&draft), ITEMS) {
                    shell.request(false);
                }
            }
            Err(Action::Parse) => {
                // parseBrowseResponse released the rows before it failed.
                shell.close_routing(false);
                if self.show(shell, Some(&draft), ITEMS) {
                    shell.fail(STR_PARSE_FEED_FAILED, b"");
                }
            }
            Err(other) => {
                Self::merge(shell, &draft);
                self.run(shell, other);
            }
        }
    }

    /// openList: the list notice first, when it has one.
    #[inline(never)]
    fn open_list(&mut self, shell: &Shell<Self>, index: usize) {
        match self.host.notice(index) {
            Err(action) => self.run(shell, action),
            Ok(None) => {
                shell.rows(|_, state| state.current_list = index as i32);
                self.start(shell);
            }
            Ok(Some(n)) => {
                if self.confirm(shell, &n.heading, &n.message, &n.cancel, &n.confirm) {
                    self.pending = Pending::Notice(index);
                } else {
                    shell.fail(STR_MEMORY_ERROR, b"");
                }
            }
        }
    }

    /// startActivityForResult(ConfirmationActivity(heading, body, cancel,
    /// confirm)).
    #[inline(never)]
    fn confirm(
        &self,
        shell: &Shell<Self>,
        heading: &[u8],
        body: &[u8],
        cancel: &[u8],
        confirm: &[u8],
    ) -> bool {
        let mut launch: abi::DialogLaunch = unsafe { core::mem::zeroed() };
        launch.heading = abi::Text::from_bytes(heading);
        launch.body = abi::Text::from_bytes(body);
        launch.cancel = abi::Text::from_bytes(cancel);
        launch.confirm = abi::Text::from_bytes(confirm);
        dialog::create_launch(&abi::Launch::new(
            abi::DIALOG,
            abi::LaunchPayload::Dialog(&launch),
        ))
        .is_some_and(|owner| shell.push(owner))
    }

    /// confirmUninstallPlugin.
    #[inline(never)]
    fn uninstall(&mut self, shell: &Shell<Self>, row: i32) {
        let state = shell.state(|s| *s);
        let Some(removal) = self.host.removal(&self.visit, &state, row) else {
            // Stay, or the memory error when the copies failed.
            self.run(shell, Action::Stay);
            return;
        };
        let index = row as usize - usize::from(self.visit.prompt);
        let app = shell.app();
        let title = &self.host.entries[index].title;
        let title = &title[..title.iter().position(|&b| b == 0).unwrap_or(title.len())];
        let mut message = [0u8; 255];
        let n = format(
            tr_bytes(app, STR_PLUGIN_UNINSTALL_CONFIRM),
            title,
            &mut message,
        );
        if self.confirm(
            shell,
            tr_bytes(app, STR_PLUGIN_UNINSTALL_TITLE),
            &message[..n],
            tr_bytes(app, STR_CANCEL),
            tr_bytes(app, STR_PLUGIN_UNINSTALL),
        ) {
            self.pending = Pending::Removal(removal);
        } else {
            shell.fail(STR_MEMORY_ERROR, b"");
        }
    }

    /// The README as a plain paged text view (xp_app_definition_open_native).
    #[inline(never)]
    fn readme(&mut self, shell: &Shell<Self>, index: usize) {
        let Some(entry) = self.host.entries.get(index) else {
            return;
        };
        let Some(path) = join(&[&entry.dir, b"/README.md\0"]) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        if path[..path.len() - 1].contains(&0) {
            return;
        }
        let mut storage = MaybeUninit::<ReadmeStorage>::uninit();
        unsafe {
            // Storage.readFileToString("PCAT", path, MAX_README_BYTES).
            let services = (PHYSICAL.readme)(
                storage.as_mut_ptr(),
                path.as_ptr().cast(),
                transport_span(&entry.title),
            );
            let read =
                crate::hal::storage::xp_hal_read_string(services, super::super::README_LIMIT);
            let transfer = (PHYSICAL.readme_done)(storage.as_mut_ptr(), read);
            if !transfer.is_null() {
                if crate::app::definition::xp_app_definition_open_native(transfer.cast()) == 0 {
                    shell.fail(STR_MEMORY_ERROR, b"");
                }
            }
            (PHYSICAL.release_readme)(storage.as_mut_ptr());
        }
    }

    /// PluginHubInstallActivity(showConfirmation = false).
    #[inline(never)]
    fn install_hub(&mut self, shell: &Shell<Self>) -> bool {
        match crate::app::catalog::hub::create().map(|owner| shell.push(owner)) {
            Some(true) => {
                self.pending = Pending::Hub;
                true
            }
            _ => {
                shell.fail(STR_MEMORY_ERROR, b"");
                false
            }
        }
    }

    /// showItemDetails.
    #[inline(never)]
    fn details(&mut self, shell: &Shell<Self>, index: usize) {
        if index >= self.host.rows.len() {
            return;
        }
        // A lookup that ran out of memory shows the memory error, not
        // partial details.
        let found = self.host.details(index);
        let Some(found) = found.filter(|_| !self.host.out_of_memory()) else {
            self.run(shell, Action::Error);
            return;
        };
        let app = shell.app();
        let item = &self.host.rows[index];
        let [title, _, _, _, version, _] = &item.row.fields;
        let fact = |label: u16, value: &[u8]| {
            if value.is_empty() {
                Some(Vec::new())
            } else {
                join(&[tr_bytes(app, label), b": ", value])
            }
        };
        let status: &[u8] = match item.status {
            Badge::Installed => tr_bytes(app, STR_INSTALLED),
            Badge::Update => tr_bytes(app, STR_UPDATE_AVAILABLE),
            _ => b"",
        };
        let available = matches!(item.status, Badge::Available) && !version.is_empty();
        let (Some(author), Some(source), Some(metadata)) = (
            fact(STR_AUTHOR, &found.author),
            fact(STR_REPOSITORY, &found.repository),
            metadata(app, version, status, available),
        ) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let tracks = self
            .host
            .doc
            .as_ref()
            .is_some_and(|d| !d.fields[4].is_empty());
        let action = match item.status {
            Badge::Update => STR_UPDATE,
            _ if tracks => STR_INSTALL,
            _ => STR_FETCH,
        };
        let header = self
            .host
            .active
            .and_then(|i| self.host.entries.get(i))
            .map_or(tr_bytes(app, STR_PLUGINS), |e| e.title.as_slice());
        let launch = crate::app::catalog::details::Spec {
            header,
            title,
            author: &author,
            source: &source,
            metadata: &metadata,
            cover: b"",
            status: b"",
            copies: b"",
            holds: b"",
            heading: b"",
            description: &found.description,
            action: tr_bytes(app, action),
            show_cover: false,
            html: found.html,
            temporary: false,
        };
        let count = self.host.rows.len();
        let pushed = self.visit.details(index, count, || {
            crate::app::catalog::details::create(app, launch).is_some_and(|owner| shell.push(owner))
        });
        if pushed {
            self.pending = Pending::Details;
        } else {
            shell.fail(STR_MEMORY_ERROR, b"");
        }
    }

    /// downloadItem.
    fn download(&mut self, shell: &Shell<Self>, index: usize) {
        // The file GET runs under download_row. The screen steps before and
        // after it stay out of line so their locals are not on the stack
        // during the transfer; the order is unchanged.
        if !self.prepare_download(shell, index) {
            return;
        }
        let mut draft = Draft::new(shell);
        let result = self.host.download_row(&self.visit, &mut draft.state, index);
        self.end_download(shell, &draft, result);
    }

    /// Show the download screen and free the rows before TLS needs the heap.
    #[inline(never)]
    fn prepare_download(&mut self, shell: &Shell<Self>, index: usize) -> bool {
        let Some(item) = self.host.rows.get(index) else {
            return false;
        };
        // Own only the selected item's metadata while TLS needs the heap.
        let mut empty = Group::default();
        // As a memory error after the transfer, no finishDownload follows.
        if !Self::copied(shell, shell.begin_download(&item.row.fields[0])) {
            return false;
        }
        shell.close_routing(false);
        shell.rows(|view, _| core::mem::swap(&mut view.items, &mut empty));
        drop(empty);
        shell.request_and_wait();
        self.host.detail = Vec::new();
        true
    }

    #[inline(never)]
    fn end_download(
        &mut self,
        shell: &Shell<Self>,
        draft: &Draft,
        result: Result<(), install::Failure>,
    ) {
        shell.close_routing(false);
        if result == Err(install::Failure::Reparse) {
            if self.show(shell, Some(draft), ITEMS) {
                shell.fail(STR_PARSE_FEED_FAILED, b"");
            }
            return;
        }
        if !self.show(shell, Some(draft), ITEMS) {
            return;
        }
        let code = match result {
            Ok(()) => Download::Ok,
            Err(install::Failure::File) => Download::FileError,
            Err(install::Failure::TooLarge) => Download::RequestTooLarge,
            Err(install::Failure::Cancelled) => Download::Aborted,
            Err(install::Failure::Transfer(code, _)) => transfer_result(code),
            Err(_) => Download::HttpError,
        };
        let detail = core::mem::take(&mut self.host.detail);
        shell.finish_download(code, &detail);
    }

    /// beginAuth.
    #[inline(never)]
    fn begin_auth(&mut self, shell: &Shell<Self>) {
        if !Self::copied(shell, shell.begin_loading()) {
            return;
        }
        let mut draft = Draft::new(shell);
        match self.host.begin_login(&mut draft.state, || shell.now()) {
            Ok(challenge) => {
                self.challenge = Some(challenge);
                draft.state.set_mode(AUTH);
                if self.show(shell, Some(&draft), 0) {
                    shell.request(false);
                }
            }
            Err(failure) => {
                Self::merge(shell, &draft);
                self.auth_failed(shell, failure);
            }
        }
    }
    fn auth_failed(&mut self, shell: &Shell<Self>, failure: AuthFailure) {
        let message = match failure {
            _ if self.host.take_memory() => STR_MEMORY_ERROR,
            AuthFailure::Allocation => STR_MEMORY_ERROR,
            AuthFailure::Refused => STR_FETCH_FEED_FAILED,
            AuthFailure::Authentication => STR_PLUGIN_AUTH_FAILED,
        };
        shell.fail(message, b"")
    }

    /// pollAuth.
    #[inline(never)]
    fn poll_auth(&mut self, shell: &Shell<Self>) {
        let Some(mut challenge) = self.challenge.take() else {
            return;
        };
        let mut draft = Draft::new(shell);
        let result =
            self.host
                .poll_login(&mut self.visit, &mut draft.state, &mut challenge, || {
                    shell.now()
                });
        self.challenge = Some(challenge);
        match result {
            Ok(Action::Stay) => {
                Self::merge(shell, &draft);
                // Keep polling, or the memory error when the poll ran out.
                self.run(shell, Action::Stay)
            }
            Ok(action) => {
                if self.show(shell, Some(&draft), LISTS) {
                    self.run(shell, action)
                }
            }
            Err(failure) => {
                Self::merge(shell, &draft);
                self.auth_failed(shell, failure)
            }
        }
    }
}

/// HttpDownloader::DownloadError from its number.
fn transfer_result(code: u32) -> Download {
    match code {
        0 => Download::Ok,
        2 => Download::FileError,
        3 => Download::Aborted,
        4 => Download::Unauthorized,
        5 => Download::RequestTooLarge,
        _ => Download::HttpError,
    }
}

/// The details metadata: "Version x" and the row status, joined by " · ".
fn metadata(app: &App, version: &[u8], status: &[u8], available: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut add = |parts: &[&[u8]]| -> Option<()> {
        let n: usize = parts.iter().map(|p| p.len()).sum();
        if n == 0 {
            return Some(());
        }
        out.try_reserve(n + 4).ok()?;
        if !out.is_empty() {
            out.extend_from_slice(b" \xC2\xB7 ");
        }
        for p in parts {
            out.extend_from_slice(p);
        }
        Some(())
    };
    if !version.is_empty() {
        add(&[tr_bytes(app, STR_VERSION), b" ", version])?;
    }
    if available {
        add(&[b"v", version])?;
    } else {
        add(&[status])?;
    }
    Some(out)
}

fn transport_span(bytes: &[u8]) -> crate::plugin::Span {
    crate::plugin::drain::catalog::device::span(bytes)
}

#[no_mangle]
unsafe extern "C" fn xp_plugin_catalog_replay(
    owner: *mut core::ffi::c_void,
    visit: crate::app::koreader_view::replay::Use,
    context: *mut core::ffi::c_void,
    rows: *mut core::ffi::c_void,
    repeat: bool,
) -> bool {
    crate::app::catalog::shell::paint::replay::<Catalog>(owner, visit, context, rows, repeat)
}

impl Screen for Catalog {
    const REPLAY: crate::app::koreader_view::replay::Replay = xp_plugin_catalog_replay;
    type Rows = View;
    const NAME: &'static [u8] = b"PluginCatalog";
    const APP_KIND: u8 = abi::PLUGINS;
    const UI_KIND: u8 = PLUGINS;

    /// onEnter.
    fn enter(&mut self, shell: &Shell<Self>) {
        self.host.io.shell = shell;
        #[cfg(feature = "ui-oracle")]
        if let Some(case) = shell.staged() {
            if oracle::stage(self, shell, case) {
                return;
            }
        }
        self.picker(shell);
    }
    /// onExit: drop the rows and the session before the radio teardown.
    fn exit(&mut self, shell: &Shell<Self>) {
        let mut empty = Group::default();
        shell.rows(|view, _| core::mem::swap(&mut view.items, &mut empty));
        drop(empty);
        self.host.rows = Vec::new();
        self.visit.exit(&mut self.host);
    }
    /// activateIndex.
    fn activate(&mut self, shell: &Shell<Self>, index: i32) {
        let mut draft = Draft::new(shell);
        let action = self.host.activate(&mut self.visit, &mut draft.state, index);
        Self::merge(shell, &draft);
        self.run(shell, action);
    }
    /// onBackButton. The catalog launches as root: Back on the picker goes
    /// Home.
    fn back(&mut self, shell: &Shell<Self>, _: u32) {
        let mut draft = Draft::new(shell);
        let action = self.visit.back(&mut draft.state, true);
        // Leaving a search clears the header query.
        if self.show(shell, Some(&draft), 0) {
            self.run(shell, action)
        }
    }
    /// catalogEffect.
    fn effect(&mut self, shell: &Shell<Self>, action: driver::Action, value: i32) {
        match action {
            driver::Action::Complete => {
                shell.close_routing(false);
                shell.set_mode(BROWSING);
                shell.request(false);
            }
            driver::Action::PollAuth => self.poll_auth(shell),
            driver::Action::Uninstall => self.uninstall(shell, value),
            driver::Action::HubOption => {
                let action = self.visit.hub_option(&mut self.host, value);
                // A Hub that cannot be created returns before requestUpdate.
                if action == Action::InstallHub && !self.install_hub(shell) {
                    return;
                }
                if action != Action::InstallHub {
                    self.run(shell, action);
                }
                shell.request(false);
            }
            _ => {}
        }
    }
    /// startBrowse after the Wi-Fi check.
    fn browse(&mut self, shell: &Shell<Self>) {
        self.start(shell)
    }
    /// retryBrowse.
    fn retry(&mut self, shell: &Shell<Self>) {
        let state = shell.state(|s| *s);
        if state.mode == NO_TOKEN && state.plugin_flags & DEVICE_CODE != 0 {
            self.begin_auth(shell);
        } else if self.visit.index_pending || self.visit.wants_lists(&state) {
            self.start(shell);
        } else if Self::copied(shell, shell.begin_loading()) {
            self.fetch_page(shell, state.page);
        }
    }
    /// performSearch.
    fn search(&mut self, shell: &Shell<Self>, query: &[u8]) {
        let mut draft = Draft::new(shell);
        let action = self.visit.search(&mut draft.state, query);
        if action == Action::Refresh {
            shell.request(false);
            return;
        }
        shell.close_routing(false);
        if self.show(shell, Some(&draft), 0) {
            self.run(shell, action)
        }
    }
    /// downloadFinished.
    fn download_finished(&mut self, shell: &Shell<Self>, cancelled: bool) {
        shell.set_mode(if cancelled { BROWSING } else { DONE });
        shell.request(false);
    }
    fn failed_push(&mut self) {
        self.pending = Pending::None;
        self.visit.details = None;
    }
    fn returned(&mut self, shell: &Shell<Self>, result: Returned<'_>) {
        let Returned::Other(result) = result else {
            return;
        };
        let confirmed = matches!(
            result,
            ActivityResult::Dialog(Some(dialog::Result::Confirmed(_)))
        );
        match core::mem::replace(&mut self.pending, Pending::None) {
            Pending::None => {}
            Pending::Hub => {
                let cancelled = matches!(result, ActivityResult::CatalogClosed(true));
                let back = unsafe { (shell.app().epub.input_pressed)(0) } != 0;
                let mut draft = Draft::new(shell);
                let action = self.visit.hub_return(&mut draft.state, cancelled, back);
                Self::merge(shell, &draft);
                self.run(shell, action);
            }
            Pending::Notice(index) => {
                let mut draft = Draft::new(shell);
                let action = self
                    .host
                    .confirm(&self.visit, &mut draft.state, index, confirmed);
                Self::merge(shell, &draft);
                self.run(shell, action);
            }
            Pending::Removal(removal) => {
                if !confirmed {
                    return;
                }
                let mut draft = Draft::new(shell);
                self.host
                    .finish_removal(&mut self.visit, &mut draft.state, removal, false);
                self.challenge = None;
                shell.close_routing(false);
                if self.show(shell, Some(&draft), PICKER | LISTS | ITEMS) {
                    shell.request(false);
                }
            }
            Pending::Details => {
                if matches!(result, ActivityResult::Dialog(None)) {
                    self.failed_push();
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                }
                let cancelled = !confirmed;
                let count = self.host.rows.len();
                if let Return::Download(i) = self.visit.returned(cancelled, count) {
                    self.download(shell, i)
                }
            }
        }
    }
}

#[cfg(feature = "ui-oracle")]
mod oracle;
