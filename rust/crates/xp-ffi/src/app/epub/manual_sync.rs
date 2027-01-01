//! The activity task runs one synchronous exchange at a time. Only the model
//! crosses to the renderer. Result loans end before the Uploading draw returns.
extern crate alloc;
use super::{
    abi::{RestartPhase, XpEpubPosition, XpEpubSavedProgress},
    app_abi as abi,
    book_owner::{document, queries, ReaderBook},
    progress_native::{input, sync::*},
    section_owner::FramebufferLoan,
    session_book, Text,
};
use crate::app::{
    app,
    clippings_facade::transfer,
    exchange,
    exchange::progress::{rich, Local, Pull, Text as OwnedText},
    settings::NativeMemory,
    stable_owner::allocate,
    App, ModelCell, Owner, RenderGuard, Transition,
};
use crate::http_transfer::{
    xp_wifi_guard_enter_retire_n7_s1_s2_w3b as guard_enter,
    xp_wifi_guard_exit_retire_n7_s1_s2_w3b as guard_exit, Leaves,
};
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void},
    ptr::{self, NonNull},
};
use xp_core::{
    i18n::ids::*,
    sync::mapping::{Position, Rich, Span},
};
use xp_ui::{
    koreader::{self, Effects, Entry, Layout, Message, Next, Operation, Phase, State},
    model::{self, EffectKind, Input},
    runtime::SceneGate,
    scene::Interaction,
    settings::root::Commands,
};
mod auth;
pub(in crate::app) mod paint;
pub(in crate::app) use auth::push;
use paint::{Labels, Painting};

type Io = *mut c_void;
#[repr(C)]
pub(in crate::app) struct Physical {
    pub(in crate::app) http: unsafe extern "C" fn() -> *const Leaves,
    stop: unsafe extern "C" fn(),
    loan_frame: bool,
    orient: unsafe extern "C" fn(),
    body_font: unsafe extern "C" fn() -> i32,
    format: unsafe extern "C" fn(
        *mut Labels,
        *const c_char,
        f32,
        *const *const c_char,
        &Position,
        &Position,
        f32,
    ),
    icons: [*const u8; 2],
    pub(in crate::app) forget: unsafe extern "C" fn(Io),
    pub(in crate::app) bands: unsafe extern "C" fn() -> bool,
    pub(in crate::app) source: unsafe extern "C" fn(Io) -> *const c_void,
    pub(in crate::app) prepare_home: unsafe extern "C" fn() -> bool,
}
unsafe extern "C" {
    pub(in crate::app) safe static XP_READER_SYNC: Physical;
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Progress,
    Login,
    SignUp,
}

#[derive(Default)]
struct Model {
    state: State,
    status: *const c_char,
    gate: SceneGate,
    next: usize,
    count: u16,
    book: Option<NonNull<c_void>>,
}
#[derive(Default)]
struct Exchange {
    local: Option<Local>,
    original: Pull,
    alternate: Pull,
    adopted: bool,
    other: OwnedText,
    document: OwnedText,
    path: OwnedText,
    // Match the original nothrow request so pressure cannot turn a refused
    // session into a successful one. The C3 Records allocation was 744 bytes.
    _reserve: [u8; 12],
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<Exchange>() == 744);
impl Exchange {
    #[inline(never)]
    fn open(path: &[u8]) -> Option<alloc::boxed::Box<UnsafeCell<Self>>> {
        // SAFETY: initialize all fields before publishing the stable address.
        unsafe {
            allocate(|slot: *mut UnsafeCell<Self>| {
                slot.write(UnsafeCell::new(Self::default()));
                (*(*slot).get()).path.copy(path, false);
            })
        }
    }
    fn adopt(&mut self) {
        self.original.clear();
        self.adopted = true;
    }
    fn record(value: &Pull) -> Record {
        Record {
            path: Span::new(value.progress.bytes()),
            rich_path: Span::new(value.xpath.bytes()),
            percentage: value.percentage,
            has_rich: value.position.is_some().into(),
            rich: value.position.as_ref().map(rich).unwrap_or(Rich {
                pct: 0,
                spine: 0,
                page: 0,
                pages: 0,
                paragraph: 0,
                has_paragraph: 0,
            }),
        }
    }
}
pub(in crate::app) struct ManualSync {
    app: &'static App,
    model: ModelCell<Model>,
    path: Text,
    chapter: Text,
    xpath: Text,
    pct: f32,
    local: Position,
    remote: Cell<Position>,
    io: Option<alloc::boxed::Box<UnsafeCell<Exchange>>>,
    attempted: Cell<bool>,
    running: Cell<bool>,
    hashed: Cell<bool>,
    metadata: Cell<[Span; 2]>,
    commands: UnsafeCell<Commands<NativeMemory>>,
    screen: Screen,
    hits: UnsafeCell<[[Interaction; 2]; 2]>,
    paint: UnsafeCell<Painting>,
    frozen: bool,
}
impl Drop for ManualSync {
    fn drop(&mut self) {
        self.release_book();
        drop(self.io.take());
    }
}
pub(super) fn replace(
    path: abi::Text,
    position: &XpEpubPosition,
    saved: &XpEpubSavedProgress,
    chapter: abi::Text,
    plugin: bool,
) -> bool {
    let Some(owner) = create(
        path,
        input(position),
        saved,
        chapter,
        plugin,
        false,
        Screen::Progress,
    ) else {
        return false;
    };
    owner.app.replace(Owner::ManualSync(owner.into()));
    true
}
#[inline(never)]
fn create(
    path: abi::Text,
    local: Position,
    saved: &XpEpubSavedProgress,
    chapter: abi::Text,
    plugin: bool,
    frozen: bool,
    screen: Screen,
) -> Option<alloc::boxed::Box<ManualSync>> {
    let app = app()?;
    // All input spans are borrowed only during creation, including the plugin-only path sink.
    unsafe {
        let path = Text::copy(path.bytes()?).ok()?;
        let chapter = Text::copy(chapter.bytes()?).ok()?;
        let xpath = Text::copy(saved.xpath.bytes()?).ok()?;
        let mut owner = allocate(|p: *mut ManualSync| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).path).write(path);
            ptr::addr_of_mut!((*p).chapter).write(chapter);
            ptr::addr_of_mut!((*p).xpath).write(xpath);
            ptr::addr_of_mut!((*p).local).write(local);
            ptr::addr_of_mut!((*p).pct).write(saved.percentage);
            ptr::addr_of_mut!((*p).model).write(ModelCell::new(
                Model {
                    state: State {
                        kind: screen as u8,
                        plugin: plugin.into(),
                        ..State::default()
                    },
                    status: c"".as_ptr(),
                    ..Model::default()
                },
                app.runtime,
            ));
            ptr::addr_of_mut!((*p).remote).write(Cell::new(Position::default()));
            ptr::addr_of_mut!((*p).attempted).write(Cell::new(false));
            ptr::addr_of_mut!((*p).running).write(Cell::new(false));
            ptr::addr_of_mut!((*p).hashed).write(Cell::new(false));
            ptr::addr_of_mut!((*p).metadata).write(Cell::new([Span::new(b""); 2]));
            ptr::addr_of_mut!((*p).commands).write(UnsafeCell::new(Commands::new()));
            ptr::addr_of_mut!((*p).screen).write(screen);
            ptr::addr_of_mut!((*p).hits).write_bytes(0, 1);
            ptr::addr_of_mut!((*p).paint).write_bytes(0, 1);
            ptr::addr_of_mut!((*p).io).write(None);
            ptr::addr_of_mut!((*p).frozen).write(frozen);
        })?;
        if screen != Screen::Progress {
            return Some(owner);
        }
        owner.io = Some(Exchange::open(owner.path.bytes())?);
        Some(owner)
    }
}
impl ManualSync {
    #[cfg(feature = "serial-control")]
    pub(in crate::app) fn control_name(&self) -> &'static core::ffi::CStr {
        if self.screen == Screen::Progress {
            c"KOReaderSync"
        } else {
            c"KOReaderAuth"
        }
    }
    // The synchronous service owns mutation. Painting only reads the completed
    // primary record on the result screen.
    fn exchange(&self) -> *mut Exchange {
        self.io.as_ref().expect("progress screen").get()
    }
    fn release_scratch(&self) {
        let io = self.exchange();
        // SAFETY: the render task may already be painting the selected result.
        // Only the activity task touches the other row and upload.
        unsafe {
            (*io).local = None;
            let unused = if (*io).adopted {
                &mut (*io).original
            } else {
                &mut (*io).alternate
            };
            unused.clear();
        }
    }
    fn selected(&self) -> &Pull {
        self.pull(false)
    }
    fn pull(&self, alternate: bool) -> &Pull {
        let io = self.exchange();
        // SAFETY: The activity fixes adoption before publishing the result.
        if alternate || unsafe { (*io).adopted } {
            // SAFETY: The selected alternate stays immutable through rendering.
            unsafe { &(*io).alternate }
        } else {
            // SAFETY: The original row stays immutable while it is selected.
            unsafe { &(*io).original }
        }
    }
    fn raw(&self) -> Io {
        ptr::from_ref(self).cast_mut().cast()
    }
    fn tr(&self, key: u16) -> *const c_char {
        unsafe { self.app.resources.translate(key).data.cast() }
    }
    pub(in crate::app) fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: u8::MAX,
            prevent_sleep: self.model.with(|m| m.state.busy().into()),
            ..unsafe { core::mem::zeroed() }
        }
    }
    fn load_book(&self) -> Option<NonNull<c_void>> {
        if self.attempted.replace(true) {
            return self.model.with(|m| m.book);
        }
        let cache = session_book::find_cache_path(&self.path, self.app.epub, self.app.resources)?;
        // SAFETY: The cache path stays live through the synchronous existence check.
        if unsafe { (self.app.resources.path_exists)(cache.wire()) } == 0 {
            // SAFETY: The same owned path is valid through directory creation.
            unsafe { (self.app.epub.path_mkdir)(cache.wire()) };
        }
        let app = app()?;
        let mut path = Text::copy(self.path.bytes()).ok()?;
        let cache = Text::copy(cache.bytes()).ok()?;
        let book = ReaderBook::load_sync(
            &mut path,
            cache,
            app.resources,
            app.epub,
            app.runtime.now_ms,
        )?;
        let raw = ReaderBook::into_raw(book);
        // SAFETY: The cache-only owner keeps these spans live until release_book clears them.
        let (title, author) = unsafe { raw.cast::<ReaderBook>().as_ref() }.sync_title_author();
        self.metadata.set([Span::new(title), Span::new(author)]);
        self.model.with(|m| m.book = Some(raw));
        Some(raw)
    }
    fn release_book(&self) {
        if let Some(book) = self.model.with(|m| m.book.take()) {
            self.metadata.set([Span::new(b""); 2]);
            // SAFETY: Taking the only handle and clearing both spans ends every loan.
            unsafe { ReaderBook::close(book) }
        }
    }
    // The activity task alone mutates the upload. Keep the selected row
    // independent of this borrow, even while the result screen is visible.
    fn with_upload<R>(&self, write: impl FnOnce(&mut Option<Local>, &[u8], &[u8]) -> R) -> R {
        let io = self.exchange();
        // SAFETY: The activity task owns the upload slot exclusively during this visit.
        let local = unsafe { &mut (*io).local };
        // SAFETY: The document is disjoint from the upload and stable until return.
        let document = unsafe { &(*io).document }.bytes();
        // SAFETY: The exchange owns the independent path for the entire visit.
        let path = unsafe { &(*io).path }.bytes();
        write(local, document, path)
    }
    fn adopt(&self) {
        // SAFETY: The activity exclusively selects a row before publishing the result.
        unsafe { &mut *self.exchange() }.adopt()
    }
    #[inline(never)]
    fn run(&self, upload: bool) {
        if self.running.replace(true) {
            return;
        }
        // SAFETY: The live sync activity has an installed HTTP provider.
        let http = unsafe { (XP_READER_SYNC.http)() };
        // SAFETY: The provider returns the non-null table owned by the app.
        let http = unsafe { &*http };
        // SAFETY: Both leaves belong to this HTTP table and outlive the guard.
        let guard = (!upload).then(|| unsafe { guard_enter(http.radio, http.diagnostics) });
        let opts = crate::sync::progress(self.pct);
        let build = || prepare_upload(self, &opts, self.path.bytes(), &self.local);
        if upload {
            koreader::upload(self, build);
        } else {
            let app = app().expect("active sync child");
            koreader::sync(
                opts,
                self,
                build,
                |alternate| {
                    resolve(
                        self,
                        opts.local_percentage,
                        alternate,
                        app.runtime,
                        app.epub,
                    )
                },
                |commit| commit.save(app.epub),
            );
        }
        self.release_scratch();
        if let Some(token) = guard {
            // SAFETY: This token came from the matching entry above and is consumed once.
            unsafe { guard_exit(token, http.radio, http.diagnostics) }
        }
        self.running.set(false);
    }
    #[inline(never)]
    fn event(&self, event: Entry) {
        let plugin = self.model.with(|m| m.state.plugin);
        if matches!(
            koreader::entry(
                event,
                plugin != 0,
                self,
                crate::app::push_sync_wifi,
                crate::plugin::drain::after_join
            ),
            Next::StartSync
        ) {
            self.run(false)
        }
    }
    // Keep the sync logger and teardown out of the shared activity frames.
    // Sleep-cover loading uses the same dispatcher on the loop task.
    #[inline(never)]
    pub(in crate::app) fn enter(&self) {
        if self.screen != Screen::Progress {
            return self.enter_auth();
        }
        super::book_owner::log::message(
            self.app.epub,
            0,
            b"ACT",
            format_args!("Entering activity: KOReaderSync"),
        );
        self.event(Entry::Enter)
    }
    pub(in crate::app) fn joined(&self, cancelled: bool) {
        if self.screen != Screen::Progress {
            return self.auth_joined(cancelled);
        }
        self.event(if cancelled {
            Entry::Cancelled
        } else {
            Entry::Connected
        })
    }
    #[inline(never)]
    pub(in crate::app) fn exit(&self) {
        unsafe {
            (XP_READER_SYNC.forget)(self.raw());
            (*self.commands.get()).clear();
            if self.screen != Screen::Progress {
                return self.exit_auth();
            }
            super::book_owner::log::message(
                self.app.epub,
                0,
                b"ACT",
                format_args!("Exiting activity: KOReaderSync"),
            );
            if self.model.with(|m| m.state.wifi_activated != 0) {
                let leaves = self.app.epub;
                (leaves.wifi_disconnect)(0);
                (self.app.runtime.delay_ms)(30);
                if (leaves.restart_reader)(RestartPhase::Prepare as u8) != 0 {
                    let r = self.app.resources;
                    r.popup_draw(r.translate(STR_LOADING_POPUP));
                    (leaves.restart_reader)(RestartPhase::Finish as u8);
                }
            }
        }
    }
    fn return_reader(&self) {
        self.app.open_path(self.path.bytes(), false);
    }
    fn hash(&self, alternate: bool) -> bool {
        let filename = crate::sync::filename() ^ alternate;
        let Some(hash) = document::hash(self.app.epub, &self.path, true, filename) else {
            return false;
        };
        // SAFETY: the activity task is inside one synchronous hash operation.
        let io = unsafe { &mut *self.exchange() };
        let target = if alternate {
            &mut io.other
        } else {
            &mut io.document
        };
        target.copy(hash.as_ref(), false);
        let ready =
            !hash.as_ref().is_empty() && (!alternate || hash.as_ref() != io.document.bytes());
        if !alternate {
            self.hashed.set(ready)
        }
        ready
    }
    #[inline(never)]
    fn extensions(&self) -> bool {
        let loan = XP_READER_SYNC.loan_frame;
        let _lock = loan.then(|| RenderGuard {
            runtime: self.app.runtime,
            token: unsafe { (self.app.runtime.render_lock)() },
        });
        let leaves = self.app.epub;
        let _loan =
            loan.then(|| FramebufferLoan::new(leaves.framebuffer_lend, leaves.framebuffer_restore));
        unsafe {
            let io = &*self.exchange();
            let ok = (leaves.has_sync_credentials)() != 0
                && transfer::sync(self.path.wire(), io.document.bytes());
            exchange::extensions(io.path.bytes(), io.document.bytes());
            ok
        }
    }
    fn publish(&self, phase: u8, b: u32, plugin: bool) {
        let text = if plugin {
            self.tr(STR_SYNC_PROGRESS)
        } else {
            match b as u8 {
                0 if phase == Phase::Failed as u8 => c"".as_ptr(),
                1 => self.tr(STR_CALC_HASH),
                2 => self.tr(STR_HASH_FAILED),
                3 => self.tr(STR_SYNCING_CLIPPINGS),
                4 => self.tr(STR_CLIPPING_SYNC_FAILED),
                5 => self.tr(STR_FETCH_PROGRESS),
                6 => self.tr(STR_UPLOAD_PROGRESS),
                7 => self.tr(STR_SAVE_PROGRESS_FAILED),
                x if x == Message::WifiFailed as u8 => self.tr(STR_WIFI_CONN_FAILED),
                x if x == Message::AuthBusy as u8 => self.tr(if self.screen == Screen::SignUp {
                    STR_CREATING_ACCOUNT
                } else {
                    STR_AUTHENTICATING
                }),
                x if x == Message::AuthOk as u8 => self.tr(if self.screen == Screen::SignUp {
                    STR_ACCOUNT_CREATED
                } else {
                    STR_AUTH_SUCCESS
                }),
                x if x == Message::UserExists as u8 => self.tr(STR_USERNAME_TAKEN),
                x if x == Message::ServiceError as u8 => {
                    crate::sync::xp_sync_error_string((b >> 8) & 255)
                }
                _ => ptr::null(),
            }
        };
        self.model.with(|m| {
            m.state.publish(phase, (b >> 16) as u8);
            if !text.is_null() {
                m.status = text
            }
        });
    }
}
impl Effects for ManualSync {
    #[inline(never)]
    fn call(&self, op: Operation, a: u32, b: u32) -> u32 {
        let owner = self;
        // The activity task serializes the HAL calls and exchange mutations.
        let app = owner.app;

        use Operation::*;
        match op {
            Initialize => {
                // SAFETY: Initialization runs on the activity task with its display attached.
                unsafe { (XP_READER_SYNC.orient)() };
                // SAFETY: The activity owns the uninitialized screen before its first paint.
                if !unsafe { owner.initialize() } {
                    return 0;
                }
                if owner.frozen {
                    app.request(false);
                    return 2;
                }
                let smart = crate::sync::smart();
                owner.model.with(|m| m.state.smart = smart);
                return 1;
            }
            // SAFETY: The app retains its credential service during this query.
            HasCredentials => return unsafe { (app.epub.has_sync_credentials)() }.into(),
            ActivateWifi => {
                owner.model.with(|m| m.state.wifi_activated = 1);
                // SAFETY: The active application owns the radio for this status read.
                return unsafe { (app.epub.wifi_connected)() }.into();
            }
            // SAFETY: The activity owns the sleep policy while sync is running.
            DisableSleep => unsafe { (app.epub.sync_disable_sleep)() },
            PluginProgress => owner.publish(Phase::Syncing as u8, 0, true),
            Publish => owner.publish(a as u8, b, false),
            Repaint => {
                if a == 2 {
                    // SAFETY: The activity waits outside the render lock on its own child.
                    unsafe { (app.epub.child_selection_physical.wait_paint)() }
                } else {
                    // The Wi-Fi pop requests an update after delivering the result.
                    // Queue the choice with it so a fast renderer cannot paint twice.
                    app.request(
                        a != 0 && owner.model.with(|m| m.state.phase != Phase::Result as u8),
                    )
                }
            }
            // SAFETY: The active runtime clock outlives the model update.
            MarkReturn => owner
                .model
                .with(|m| m.state.mark_return(unsafe { (app.runtime.now_ms)() })),
            ReturnReader => owner.return_reader(),
            HashPrimary | HashAlternate => return owner.hash(matches!(op, HashAlternate)).into(),
            FetchPrimary => {
                // SAFETY: The activity exclusively fills this exchange before publication.
                let io = unsafe { &mut *owner.exchange() };
                if !crate::sync::clippings() {
                    exchange::extensions(io.path.bytes(), io.document.bytes())
                }
                return io.original.fetch(io.document.bytes());
            }
            FetchAlternate => {
                // SAFETY: The alternate fetch finishes before either result is published.
                let io = unsafe { &mut *owner.exchange() };
                let result = io.alternate.fetch(io.other.bytes());
                io.other = OwnedText::default();
                return result;
            }
            AdoptAlternate => owner.adopt(),
            LoadBook => return owner.load_book().is_some().into(),
            ClipSync => return owner.extensions().into(),
            ReleaseBook => owner.release_book(),
            UploadSend => {
                // SAFETY: The live sync activity has an installed HTTP provider.
                let http = unsafe { (XP_READER_SYNC.http)() };
                // SAFETY: The provider returns the non-null table owned by the app.
                let http = unsafe { &*http };
                // SAFETY: The upload keeps these HTTP leaves alive through guard exit.
                let token = unsafe { guard_enter(http.radio, http.diagnostics) };
                // SAFETY: The activity holds the prepared upload through the synchronous send.
                let result = unsafe { &(*owner.exchange()).local }
                    .as_ref()
                    .expect("prepared upload")
                    .send();
                // SAFETY: The upload consumes its own token with the same leaves.
                unsafe { guard_exit(token, http.radio, http.diagnostics) };
                return result;
            }
            // SAFETY: The activity ends radio use after the synchronous request.
            RadioStop => unsafe { (XP_READER_SYNC.stop)() },
            AuthRequest => return crate::sync::protocol::login(a != 0),
            JoinFailed | Diagnostic => {}
        }
        0
    }
}

impl UploadTarget for ManualSync {
    fn write(&self, rich: Option<&Rich>, filename: Option<&[u8]>) -> Option<NonNull<c_void>> {
        self.release_scratch();
        self.with_upload(|slot, document, _| {
            let local = slot.insert(Local::default());
            local.document(document);
            local.write(self.xpath.bytes(), self.pct, rich, false);
            let name = filename?;
            let book = self.load_book();
            let [title, author] = self.metadata.get();
            // SAFETY: The cache-only owner retains the title until ReleaseBook.
            let title = unsafe { exchange::bytes(title) };
            // SAFETY: The same owner retains the author through metadata copying.
            let fields = [name, title, unsafe { exchange::bytes(author) }];
            local.metadata(fields, false);
            book
        })
    }

    fn extended(&self, fields: Option<Extended<'_>>) {
        if let Some(m) = fields {
            self.with_upload(|slot, _, _| {
                if let Some(local) = slot {
                    local.extended(m.fields, m.index, false);
                }
            });
        }
    }

    fn sidecar(&self) {
        self.with_upload(|slot, _, path| {
            if let Some(local) = slot {
                local.sidecar(path, false);
            }
        });
    }
}

impl ProgressSource for ManualSync {
    fn read(&self, alternate: bool, out: &mut Records) {
        out.book = self.model.with(|m| m.book.unwrap().as_ptr());
        out.local = self.local;
        out.primary = Exchange::record(self.selected());
        if alternate {
            out.alternate = Exchange::record(self.pull(true));
        }
    }

    fn select(&self, _compared: bool, alternate: bool, position: &Position) {
        self.remote.set(*position);
        if alternate {
            self.adopt();
        }
    }
}

// Linked only by the UI oracle. The fixture supplies a local cache and a
// synchronous result initializer. Entry never joins Wi-Fi. The credential-free
// card also exercises the normal missing-credentials exit on Upload Local.
#[no_mangle]
unsafe extern "C" fn xp_reader_sync_fixture(phase: u8, message: u8) {
    let local = Position {
        page: 2,
        pages: 10,
        ..Position::default()
    };
    let saved = XpEpubSavedProgress {
        xpath: abi::Text::from_bytes(b"/body/DocFragment[1]/body/p[3]"),
        percentage: 0.25,
    };
    let Some(owner) = create(
        abi::Text::from_bytes(b"/Oracle.epub"),
        local,
        &saved,
        abi::Text::from_bytes(b"First chapter"),
        false,
        true,
        Screen::Progress,
    ) else {
        return;
    };
    if phase == Phase::Result as u8 {
        let remote = &mut (*owner.exchange()).original;
        remote.percentage = 0.75;
        remote.device.copy(b"Oracle reader", false);
        owner.remote.set(Position {
            spine: 1,
            page: 3,
            pages: 10,
            ..Position::default()
        });
        if owner.load_book().is_none() {
            return;
        }
    }
    owner.publish(phase, message.into(), false);
    owner.app.replace(Owner::ManualSync(owner.into()));
}

// Shipping host fixture. Join at the Wi-Fi completion boundary, after layout
// initialization, so the test needs neither a renderer nor a radio.
#[cfg(all(feature = "chapter-test", not(crust_shipping)))]
#[no_mangle]
unsafe extern "C" fn xp_test_sync_completion(confirm: bool) -> u8 {
    let saved = XpEpubSavedProgress {
        xpath: abi::Text::from_bytes(b"/body/DocFragment[1]/body/p[3]"),
        percentage: 0.25,
    };
    let owner = create(
        abi::Text::from_bytes(b"/session.epub"),
        Position {
            page: 2,
            pages: 10,
            ..Position::default()
        },
        &saved,
        abi::Text::from_bytes(b"Chapter"),
        false,
        false,
        Screen::Progress,
    )
    .unwrap();
    assert_eq!(owner.call(Operation::ActivateWifi, 0, 0), 1);
    owner.joined(false);
    if confirm {
        owner.input(Input {
            released: model::CONFIRM,
            ..Input::default()
        });
    }
    let phase = owner.model.with(|m| m.state.phase);
    owner.exit();
    phase
}
