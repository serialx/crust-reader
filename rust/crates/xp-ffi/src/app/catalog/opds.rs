#![allow(unsafe_code)]
//! OPDS book browser on the catalog shell: the Rust owner of what
//! OpdsBookBrowserActivity did. Each step follows the native function named
//! in its comment. The shell owns the model, Wi-Fi, search keyboard,
//! download progress and presentation.
extern crate alloc;
use super::shell::{
    Download, Footer, Keyboard, Label, Returned, Row, Rows, Screen, Shell, Transfer,
};
use crate::app::{abi, app, resources::Text, ActivityResult, Owner};
use crate::http_transfer::opds::{self as http_opds, Http};
use crate::opds::{
    browse,
    client::{Auth, Client, Failure, Phase},
    Blocks, Draft, Entry, Feed, Kind, MAX_ENTRIES,
};
use crate::settings::opds::{browser as stores, device as servers};
use alloc::{boxed::Box, vec::Vec};
use core::{
    ffi::{c_char, CStr},
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};
use xp_core::i18n::ids::*;
use xp_ui::catalog::{driver::Action, state::*};

mod acquire;
mod details;
mod native;
#[cfg(feature = "ui-oracle")]
mod oracle;
mod requests;
mod storage;
use crate::hal::sd;
use native::{log, Log, XP_OPDS_BROWSER as IO};
use requests::Account;

const GO_HOME_MS: u32 = 1000;
const SEE_ALL_ID: &[u8] = b"opds:group-self";
// ACTION_PAGE values.
const PAGE_FIRST: i32 = 0;
const PAGE_LAST: i32 = 3;

unsafe extern "C" {
    // SAFETY: The heap query reports a size for any capability mask.
    safe fn heap_caps_get_largest_free_block(caps: u32) -> usize;
    // SAFETY: The heap query sums free bytes for any capability mask.
    safe fn heap_caps_get_free_size(caps: u32) -> usize;
}
const MALLOC_CAP_SPIRAM: u32 = 1 << 10;
const MALLOC_CAP_INTERNAL: u32 = 1 << 11;
/// ESP.getMaxAllocHeap and ESP.getMaxAllocPsram, as the SDK parser samples.
fn blocks() -> Blocks {
    Blocks {
        internal: heap_caps_get_largest_free_block(MALLOC_CAP_INTERNAL),
        psram: heap_caps_get_largest_free_block(MALLOC_CAP_SPIRAM),
    }
}
/// ESP.getFreeHeap.
fn free_heap() -> usize {
    heap_caps_get_free_size(MALLOC_CAP_INTERNAL)
}

// The client's status hook has no context. One browser exists at a time;
// Client setup publishes it and exit withdraws it before the shell is released.
static ACTIVE: AtomicPtr<Shell<Opds>> = AtomicPtr::new(ptr::null_mut());
/// onClientStatus.
fn phase(phase: Phase) {
    let shell = ACTIVE.load(Ordering::Acquire);
    if let Some(shell) = unsafe { shell.as_ref() } {
        if !shell.set_status_id(match phase {
            Phase::SigningIn => STR_OPDS_SIGNING_IN,
            Phase::Retrying => STR_LOADING,
        }) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        shell.request(true);
    }
}

/// Render-visible rows. Read under the visit lock with the painted state.
pub(in crate::app) struct Page {
    feed: Option<Feed>,
    // headerSearchTitle, feedTitle and server.name.
    search_title: Text,
    feed_title: Text,
    server_name: Text,
    links: u8,
    numbers: (i32, i32),
    search: bool,
    notice: Notice,
}
enum Notice {
    None,
    Count(Text),
    Generic,
}

impl Page {
    fn new(server_name: Text) -> Self {
        Self {
            feed: None,
            search_title: Text::default(),
            feed_title: Text::default(),
            server_name,
            links: 0,
            numbers: (0, 0),
            search: false,
            notice: Notice::None,
        }
    }
    fn entries(&self) -> &[Entry] {
        self.feed.as_ref().map_or(&[], |f| &f.entries)
    }
    /// releaseEntries: the entry vector and the truncation notice.
    fn release(&mut self) {
        self.feed = None;
        self.notice = Notice::None;
    }
}

fn file_name(text: &Text) -> &CStr {
    // SAFETY: Text::wire lends a terminated string even for empty text.
    unsafe { CStr::from_ptr(text.wire().data.cast()) }
}

fn c(text: &Text) -> *const c_char {
    if text.is_empty() {
        ptr::null()
    } else {
        text.bytes().as_ptr().cast()
    }
}
/// tr(id) in the current UI language.
fn tr(id: u16) -> *const c_char {
    app().map_or(c"".as_ptr(), |app| unsafe {
        xp_core::i18n::get((app.resources.language)(), id)
    })
}
fn tr_bytes(id: u16) -> &'static [u8] {
    unsafe { CStr::from_ptr(tr(id)) }.to_bytes()
}

impl Rows for Page {
    fn count(&self, state: &State) -> u16 {
        if state.mode == BROWSING {
            self.entries().len() as u16
        } else {
            0
        }
    }
    /// rowAt.
    fn row(&self, _: &State, index: u16) -> Option<Row> {
        let feed = self.feed.as_ref()?;
        let entry = feed.entries.get(usize::from(index))?;
        let arena = &feed.arena;
        let book = entry.kind == Kind::Book;
        let label = if arena.get(entry.id) == SEE_ALL_ID {
            tr(STR_OPDS_SEE_ALL)
        } else {
            arena.c_str(entry.title)
        };
        let value = match entry.kind {
            Kind::Navigation if entry.detail.is_empty() => c">".as_ptr(),
            Kind::Navigation => arena.c_str(entry.detail),
            Kind::Book if entry.purchase => arena.c_str(entry.detail),
            Kind::Book => ptr::null(),
        };
        Some(Row {
            // An empty title is still a row; the shell treats null as empty.
            label,
            subtitle: if book {
                arena.c_str(entry.author)
            } else {
                ptr::null()
            },
            value,
            heading: arena.c_str(entry.heading),
        })
    }
    /// browserTitle.
    fn title(&self, _: &State) -> *const c_char {
        if !self.search_title.is_empty() {
            c(&self.search_title)
        } else if !self.feed_title.is_empty() {
            c(&self.feed_title)
        } else if self.server_name.is_empty() {
            tr(STR_OPDS_BROWSER)
        } else {
            c(&self.server_name)
        }
    }
    fn text(&self, _: &State, handle: u32) -> Option<*const c_char> {
        if handle != xp_ui::catalog::view::TRUNCATION {
            return None;
        }
        Some(match &self.notice {
            Notice::None => ptr::null(),
            Notice::Count(text) => c(text),
            Notice::Generic => tr(STR_OPDS_FEED_ITEMS_TRUNCATED),
        })
    }
    /// footerLabels.
    fn footer(&self, state: &State) -> Option<Footer> {
        Some(match state.mode {
            BROWSING => {
                let entries = self.entries();
                let selected = state.list.selected;
                let mut confirm = STR_OPEN;
                if let Some(entry) = usize::try_from(selected)
                    .ok()
                    .and_then(|i| entries.get(i))
                    .filter(|e| e.kind == Kind::Book)
                {
                    confirm = if entry.purchase {
                        STR_OPDS_BUY
                    } else {
                        STR_DOWNLOAD
                    };
                }
                let search = if self.search && selected == 0 {
                    STR_SEARCH
                } else {
                    STR_DIR_UP
                };
                [
                    Label::Id(STR_BACK),
                    Label::Id(confirm),
                    Label::Id(search),
                    Label::Id(STR_DIR_DOWN),
                ]
            }
            DOWNLOADING => [
                Label::Id(STR_CANCEL),
                Label::Empty,
                Label::Empty,
                Label::Empty,
            ],
            ERROR => [
                Label::Id(STR_BACK),
                Label::Id(STR_RETRY),
                Label::Empty,
                Label::Empty,
            ],
            _ => [
                Label::Id(STR_BACK),
                Label::Empty,
                Label::Empty,
                Label::Empty,
            ],
        })
    }
    fn search(&self) -> bool {
        self.search
    }
    fn page_links(&self, _: &State) -> u8 {
        self.links
    }
    fn page_numbers(&self, _: &State) -> (i32, i32) {
        self.numbers
    }
}

/// One feed location in the navigation history.
#[derive(Default)]
struct Location {
    path: Text,
    query: Text,
}

/// Loop-side state of the browser.
pub(in crate::app) struct Opds {
    // Declared before the account it borrows, so it drops first.
    client: Option<Client<'static, Http>>,
    headers: Vec<(&'static [u8], &'static [u8])>,
    account: Box<Account>,
    current: Location,
    history: Vec<Location>,
    // Raw pagination hrefs: first, previous, next, last.
    pages: [Text; 4],
    template: Text,
    description: Text,
    template_base: Text,
    book: Option<details::Book>,
    cover: Text,
    lcp: Option<acquire::Pending>,
}

fn copy_field(index: usize, field: u32) -> Option<Text> {
    let bytes = unsafe { servers::xp_servers_field(index, field) };
    Text::copy(unsafe { crate::settings::opds::slice(bytes) }).ok()
}

/// Recheck the index before copying the selected server.
#[inline(never)]
pub(in crate::app) fn create(index: u32) -> Option<Owner> {
    let index = index as usize;
    if index >= servers::xp_servers_count() {
        return None;
    }
    let field = |f| copy_field(index, f);
    let account = Account {
        name: field(0)?,
        url: field(1)?,
        username: field(2)?,
        password: field(3)?,
        header: [(field(4)?, field(5)?), (field(6)?, field(7)?)],
        normalized: Vec::new(),
        language: Vec::new(),
        key: Vec::new(),
    };
    let (screen, page) = new_screen(account)?;
    Shell::create(screen, page)
}

/// The browser for one copied server, before its visit starts.
fn new_screen(account: Account) -> Option<(Opds, Page)> {
    let mut account =
        unsafe { crate::app::stable_owner::allocate(|p: *mut Account| p.write(account)) }?;
    let name = Text::copy(account.name.bytes()).ok()?;
    account.set_key()?;
    let screen = Opds {
        client: None,
        headers: Vec::new(),
        account,
        current: Location::default(),
        history: Vec::new(),
        pages: Default::default(),
        template: Text::default(),
        description: Text::default(),
        template_base: Text::default(),
        book: None,
        cover: Text::default(),
        lcp: None,
    };
    Some((screen, Page::new(name)))
}

impl Opds {
    fn client(&mut self) -> &mut Client<'static, Http> {
        self.client.as_mut().expect("client exists after enter")
    }
    /// UrlUtils::buildUrl(base, path).
    fn resolve(&self, base: &[u8], path: &[u8]) -> Option<Vec<u8>> {
        use crate::opds::client::Transport;
        self.client.as_ref()?.http.resolve(base, path).ok()
    }
    /// buildUrl(server.url, currentPath).
    fn feed_url(&self) -> Option<Vec<u8>> {
        self.resolve(self.account.url.bytes(), self.current.path.bytes())
    }

    /// Configure the client for this server (onEnter). The OPDS HTTP client
    /// block is allocated here; a failure leaves the browser on its error.
    fn connect(&mut self, shell: &Shell<Self>) -> bool {
        let Some(headers) = self.account.headers() else {
            return false;
        };
        self.headers = headers;
        let Ok(http) = Http::new(blocks, phase) else {
            return false;
        };
        // LANGUAGE_CODES[SETTINGS.language], read through the UI language.
        let Some(app) = app() else {
            return false;
        };
        let code = xp_core::i18n::language_code(unsafe { (app.resources.language)() });
        let mut language = Vec::new();
        if browse::accept_language(code, &mut language).is_err() {
            return false;
        }
        let Some(tokens) = stores::tokens(&self.account.key) else {
            return false;
        };
        let headers: &'static [(&[u8], &[u8])] = unsafe { &*ptr::from_ref(&self.headers[..]) };
        let implicit = native::implicit_version();
        let Some(client) = self
            .account
            .configure(http, headers, language, tokens, implicit)
        else {
            return false;
        };
        // Publish only a fully configured client, including on Retry.
        self.client = Some(client);
        ACTIVE.store(ptr::from_ref(shell).cast_mut(), Ordering::Release);
        true
    }

    /// releaseEntries.
    fn release(&self, shell: &Shell<Self>) {
        shell.rows(|page, _| {
            shell.close_routing(false);
            page.release();
        });
    }

    /// startBrowse.
    fn start(&mut self, shell: &Shell<Self>) {
        self.release(shell);
        shell.close_routing(true);
        if !shell.begin_loading() {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        self.fetch(shell);
    }

    /// setSearchQuery.
    fn set_query(&mut self, shell: &Shell<Self>, query: Text) -> bool {
        let mut quoted = Text::default();
        if !query.is_empty()
            && quoted
                .assign_parts(&["“".as_bytes(), query.bytes(), "”".as_bytes()])
                .is_err()
        {
            shell.fail(STR_MEMORY_ERROR, b"");
            return false;
        }
        shell.rows(|page, _| page.search_title = quoted);
        self.current.query = query;
        true
    }

    /// fetchFeed(currentPath).
    #[inline(never)]
    fn fetch(&mut self, shell: &Shell<Self>) {
        if self.account.url.is_empty() {
            shell.fail(STR_NO_SERVER_URL, b"");
            return;
        }
        let Some(url) = self.feed_url() else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let Opds {
            client, account, ..
        } = self;
        let client = client.as_mut().expect("client exists after enter");
        let result = requests::fetch(client, account, &url);
        // A status callback can fail during the request.
        if shell.status_failed() {
            return;
        }
        match result {
            Ok(feed) => self.show(shell, feed),
            Err(failure) => self.fetch_failed(shell, failure),
        }
    }

    #[inline(never)]
    fn fetch_failed(&mut self, shell: &Shell<Self>, failure: Failure) {
        let http = &self.client().http;
        let message = match failure {
            Failure::Allocation => STR_MEMORY_ERROR,
            Failure::CredentialsMissing => STR_SET_CREDENTIALS_FIRST,
            Failure::AuthFailed if http.last_redirected => STR_FEED_REDIRECTED,
            Failure::AuthFailed => STR_OPDS_AUTH_FAILED,
            Failure::ParseFailed => STR_PARSE_FEED_FAILED,
            _ => match browse::classify_feed_failure(http.last_status, http.last_redirected) {
                browse::FeedFailure::Unreachable => STR_FEED_UNREACHABLE,
                browse::FeedFailure::Unauthorized => STR_FEED_UNAUTHORIZED,
                browse::FeedFailure::Redirected => STR_FEED_REDIRECTED,
                browse::FeedFailure::ServerError => STR_FEED_SERVER_ERROR,
                browse::FeedFailure::Other => STR_FETCH_FEED_FAILED,
            },
        };
        shell.fail(message, b"");
    }

    /// The rest of fetchFeed after a parsed feed. Out of line so its copies
    /// do not sit in the frame under the HTTP read.
    #[inline(never)]
    fn show(&mut self, shell: &Shell<Self>, mut feed: Feed) {
        // Copy everything the loop keeps before the rows become visible.
        let copy = |s: &[u8]| Text::copy(s).ok();
        let first =
            (!feed.first.is_empty() && !feed.previous.is_empty() && feed.first != feed.previous)
                .then_some(&feed.first[..])
                .unwrap_or_default();
        let last = (!feed.last.is_empty() && !feed.next.is_empty() && feed.last != feed.next)
            .then_some(&feed.last[..])
            .unwrap_or_default();
        let (
            Some(template),
            Some(description),
            Some(title),
            Some(p0),
            Some(p1),
            Some(p2),
            Some(p3),
        ) = (
            copy(&feed.search_template),
            copy(&feed.search_description),
            copy(&feed.title),
            copy(first),
            copy(&feed.previous),
            copy(&feed.next),
            copy(last),
        )
        else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let Some(notice) = notice(&feed) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let root = self.history.is_empty();
        if install(&mut feed, root).is_err() {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        if feed.truncated() {
            native::xp_opds_truncated();
        }
        self.template = template;
        self.description = description;
        self.template_base.clear();
        self.pages = [p0, p1, p2, p3];
        let links = self
            .pages
            .iter()
            .enumerate()
            .fold(0u8, |m, (i, p)| m | (u8::from(!p.is_empty()) << i));
        let search = !self.template.is_empty() || !self.description.is_empty();
        let numbers = (feed.current_page, feed.page_count);
        let empty = feed.entries.is_empty();
        shell.rows(|page, state| {
            page.feed_title = title;
            page.links = links;
            page.numbers = numbers;
            page.search = search;
            // Reset the selection before the swap.
            state.select(0, true);
            page.feed = Some(feed);
            page.notice = notice;
        });
        if empty {
            shell.fail(STR_NO_ENTRIES, b"");
        } else {
            shell.set_mode(BROWSING);
            shell.request(false);
        }
    }

    /// navigateToEntry with an already resolved href.
    fn navigate(&mut self, shell: &Shell<Self>, href: &[u8]) {
        let paging = !href.is_empty() && self.pages.iter().any(|p| p.bytes() == href);
        let (Some(feed_url), Ok(_)) = (self.feed_url(), self.history.try_reserve(1)) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let Some(path) = self
            .resolve(&feed_url, href)
            .and_then(|p| Text::copy(&p).ok())
        else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let query = if paging {
            Text::copy(self.current.query.bytes()).ok()
        } else {
            Some(Text::default())
        };
        let Some(query) = query else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let previous = core::mem::replace(
            &mut self.current,
            Location {
                path,
                query: Text::default(),
            },
        );
        self.history.push(previous);
        if self.set_query(shell, query) {
            self.start(shell);
        }
    }

    /// downloadDestination.
    fn destination(&self, author: &[u8], title: &[u8]) -> Option<Text> {
        let folder = unsafe { &*servers::xp_servers_folder() };
        let folder_len = folder.iter().position(|&c| c == 0).unwrap_or(folder.len());
        let folder = &folder[..folder_len];
        let mut have_folder = !folder.is_empty();
        if have_folder {
            let mut path = [0u8; 65];
            path[..folder.len()].copy_from_slice(folder);
            let folder = CStr::from_bytes_until_nul(&path).ok()?;
            if !sd::exists(folder) && !sd::mkdir(folder) {
                native::mkdir_failed(folder);
                have_folder = false;
            }
        }
        let format = browse::FilenameFormat::from_setting(unsafe { *servers::xp_servers_format() });
        let mut name = Vec::new();
        browse::book_filename(author, title, format, &mut name).ok()?;
        let mut out = Text::default();
        out.assign_parts(&[if have_folder { folder } else { b"" }, b"/", &name])
            .ok()?;
        Some(out)
    }
}

/// Append facets, then the account rows on the catalog root.
fn install(feed: &mut Feed, root: bool) -> Result<(), crate::opds::Error> {
    let facets = core::mem::take(&mut feed.facets);
    feed.entries.try_reserve(facets.len())?;
    feed.entries.extend(facets);
    if root {
        let links = [
            (core::mem::take(&mut feed.shelf), STR_OPDS_SHELF),
            (core::mem::take(&mut feed.wishlist), STR_OPDS_WISHLIST),
            (core::mem::take(&mut feed.history), STR_OPDS_HISTORY),
        ];
        let mut first = true;
        for (href, label) in links {
            if href.is_empty() || feed.entries.len() >= MAX_ENTRIES {
                continue;
            }
            let mut row = Draft {
                kind: Kind::Navigation,
                href,
                ..Draft::default()
            };
            row.title.try_reserve_exact(tr_bytes(label).len())?;
            row.title.extend_from_slice(tr_bytes(label));
            if first {
                let heading = tr_bytes(STR_OPDS_MY_ACCOUNT);
                row.heading.try_reserve_exact(heading.len())?;
                row.heading.extend_from_slice(heading);
                first = false;
            }
            let entry = feed.arena.entry(&row)?;
            feed.entries.try_reserve(1)?;
            feed.entries.push(entry);
        }
    }
    Ok(())
}

/// OpdsTruncationNotice::text with an 80-byte buffer, computed once from
/// the entry count before facets and account rows are appended.
fn notice(feed: &Feed) -> Option<Notice> {
    if !feed.truncated() {
        return Some(Notice::None);
    }
    let shown = feed.entries.len();
    let total = feed.truncated_entry_total();
    if shown != 0 && total > shown {
        let mut out = Vec::new();
        let format = tr_bytes(STR_OPDS_FEED_ENTRY_LIMIT_FORMAT);
        let values = [shown as u32 as i64, total as u32 as i64];
        if browse::format_numbers(format, &values, 80, &mut out).ok()? < 80 {
            return Some(Notice::Count(Text::copy(&out).ok()?));
        }
    }
    Some(Notice::Generic)
}

#[no_mangle]
unsafe extern "C" fn xp_opds_replay(
    owner: *mut core::ffi::c_void,
    visit: crate::app::koreader_view::replay::Use,
    context: *mut core::ffi::c_void,
    rows: *mut core::ffi::c_void,
    repeat: bool,
) -> bool {
    crate::app::catalog::shell::paint::replay::<Opds>(owner, visit, context, rows, repeat)
}

impl Screen for Opds {
    const REPLAY: crate::app::koreader_view::replay::Replay = xp_opds_replay;
    type Rows = Page;
    const NAME: &'static [u8] = b"OpdsBookBrowser";
    const APP_KIND: u8 = abi::OPDS;
    const UI_KIND: u8 = BROWSER;

    /// onEnter.
    #[inline(never)]
    fn enter(&mut self, shell: &Shell<Self>) {
        #[cfg(feature = "ui-oracle")]
        if let Some(case) = shell.staged() {
            if oracle::stage(self, shell, case) {
                return;
            }
        }
        if !self.connect(shell) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        shell.set_mode(CHECK_WIFI);
        if !shell.set_status_id(STR_CHECKING_WIFI) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        if shell.check_wifi(false) {
            self.browse(shell);
        }
    }
    /// onExit.
    fn exit(&mut self, shell: &Shell<Self>) {
        self.release(shell);
        self.history.clear();
        self.remove_cover();
        self.lcp = None;
        self.client = None;
        ACTIVE.store(ptr::null_mut(), Ordering::Release);
    }
    /// activateIndex.
    #[inline(never)]
    fn activate(&mut self, shell: &Shell<Self>, index: i32) {
        let picked = shell.rows(|page, _| {
            let feed = page.feed.as_ref()?;
            let entry = feed.entries.get(usize::try_from(index).ok()?)?;
            if entry.kind == Kind::Book {
                Some(details::Book::copy(&feed.arena, entry).map(Pick::Book))
            } else {
                Some(
                    Text::copy(feed.arena.get(entry.href))
                        .ok()
                        .map(Pick::Navigate),
                )
            }
        });
        match picked {
            None => {}
            Some(None) => shell.fail(STR_MEMORY_ERROR, b""),
            Some(Some(Pick::Book(book))) => self.open_details(shell, book),
            Some(Some(Pick::Navigate(href))) => self.navigate(shell, href.bytes()),
        }
    }
    /// navigateBack.
    #[inline(never)]
    fn back(&mut self, shell: &Shell<Self>, held_ms: u32) {
        if self.history.is_empty() || held_ms >= GO_HOME_MS {
            shell.go_home();
            return;
        }
        let previous = self.history.pop().unwrap_or_default();
        self.current.path = previous.path;
        if self.set_query(shell, previous.query) {
            self.start(shell);
        }
    }
    /// catalogEffect: the page links.
    #[inline(never)]
    fn effect(&mut self, shell: &Shell<Self>, action: Action, value: i32) {
        if action != Action::Page || !(PAGE_FIRST..=PAGE_LAST).contains(&value) {
            return;
        }
        let href = &self.pages[value as usize];
        if href.is_empty() {
            return;
        }
        let Ok(href) = Text::copy(href.bytes()) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        self.navigate(shell, href.bytes());
    }
    #[inline(never)]
    fn browse(&mut self, shell: &Shell<Self>) {
        if self.client.is_none() && !self.connect(shell) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        self.start(shell);
    }
    fn failed_push(&mut self) {
        self.book = None;
        self.lcp = None;
        self.remove_cover();
    }
    fn search_prefill(&self, out: &mut Text) -> bool {
        out.assign(self.current.query.bytes()).is_ok()
    }
    /// performSearch.
    #[inline(never)]
    fn search(&mut self, shell: &Shell<Self>, query: &[u8]) {
        if query.is_empty() {
            shell.set_mode(BROWSING);
            shell.request(false);
            return;
        }
        if !shell.begin_loading() {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        // The description GET and URL work return before the feed fetch,
        // so their frame is not live under the HTTP engine.
        // The URL stays allocated until the fetch ends, as before the split.
        if let Some(_url) = self.prepare_search(shell, query) {
            self.start(shell);
        }
    }
    #[inline(never)]
    fn download_finished(&mut self, shell: &Shell<Self>, _: bool) {
        self.start(shell);
    }
    #[inline(never)]
    fn returned(&mut self, shell: &Shell<Self>, result: Returned<'_>) {
        match result {
            Returned::Keyboard(text) => self.passphrase_entered(shell, text),
            Returned::Other(result) => self.details_returned(shell, result),
        }
    }
}

enum Pick {
    Book(details::Book),
    Navigate(Text),
}

impl Opds {
    /// performSearch up to the fetch: template, URL, history and title.
    /// Returns the search URL, or None after reporting a failure.
    #[inline(never)]
    fn prepare_search(&mut self, shell: &Shell<Self>, query: &[u8]) -> Option<Vec<u8>> {
        if let Err(message) = self.ensure_template() {
            shell.fail(message, b"");
            return None;
        }
        let Some(url) = self.search_url(query) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        };
        let (Ok(path), Ok(query), Ok(_)) = (
            Text::copy(&url),
            Text::copy(query),
            self.history.try_reserve(1),
        ) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        };
        let previous = core::mem::replace(
            &mut self.current,
            Location {
                path,
                query: Text::default(),
            },
        );
        self.history.push(previous);
        self.set_query(shell, query).then_some(url)
    }
    /// ensureSearchTemplate.
    fn ensure_template(&mut self) -> Result<(), u16> {
        if !self.template.is_empty() {
            return Ok(());
        }
        if self.description.is_empty() {
            return Err(STR_FETCH_FEED_FAILED);
        }
        let desc = self
            .feed_url()
            .and_then(|feed| self.resolve(&feed, self.description.bytes()))
            .ok_or(STR_MEMORY_ERROR)?;
        let template = self.client().description(&desc).map_err(|e| match e {
            crate::opds::Error::Allocation => STR_MEMORY_ERROR,
            _ => STR_FETCH_FEED_FAILED,
        })?;
        let template = Text::copy(&template).map_err(|_| STR_MEMORY_ERROR)?;
        self.template_base = Text::copy(&desc).map_err(|_| STR_MEMORY_ERROR)?;
        self.template = template;
        Ok(())
    }
    fn search_url(&self, query: &[u8]) -> Option<Vec<u8>> {
        let encoded = crate::opds::search::percent_encode(query).ok()?;
        let expanded = crate::opds::search::expand(self.template.bytes(), &encoded).ok()?;
        let base = if self.template_base.is_empty() {
            self.feed_url()?
        } else {
            let mut v = Vec::new();
            v.try_reserve_exact(self.template_base.bytes().len()).ok()?;
            v.extend_from_slice(self.template_base.bytes());
            v
        };
        self.resolve(&base, &expanded)
    }
    fn remove_cover(&mut self) {
        if !self.cover.is_empty() {
            storage::remove_cover(&self.cover);
            self.cover.clear();
        }
    }
}

#[allow(unused_imports)]
use {ActivityResult as _, Auth as _, CStr as _, Download as _, Keyboard as _, Transfer as _};
