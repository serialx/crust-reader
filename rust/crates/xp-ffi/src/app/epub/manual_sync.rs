//! The activity task runs one synchronous exchange at a time. Only the model
//! crosses to the renderer. Result loans end before the Uploading draw returns.
extern crate alloc;
use super::{
    abi::{RestartPhase, XpEpubPosition, XpEpubSavedProgress},
    app_abi as abi,
    book_owner::{document, queries, sync::*},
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
    App, LaunchPayload, ModelCell, Owner, RenderGuard, Transition,
};
use crate::http_transfer::{
    xp_wifi_guard_enter_retire_n7_s1_s2_w3b as guard_enter,
    xp_wifi_guard_exit_retire_n7_s1_s2_w3b as guard_exit, Leaves,
};
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void},
    mem::MaybeUninit,
    ptr::{self, NonNull},
};
use xp_core::{
    i18n::ids::*,
    sync::mapping::{Position, Rich, Span},
};
use xp_ui::{
    koreader::{Layout, Message, Operation, Phase, Services, State},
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
    layout: unsafe extern "C" fn(*mut Layout, i32, bool),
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
        let io = self.exchange();
        // SAFETY: selection is fixed from publication through the result draw.
        // No borrow of the scratch or upload fields crosses onto the renderer.
        unsafe {
            if (*io).adopted {
                &(*io).alternate
            } else {
                &(*io).original
            }
        }
    }
    fn raw(&self) -> Io {
        ptr::from_ref(self).cast_mut().cast()
    }
    fn tr(&self, key: u16) -> *const c_char {
        unsafe { self.app.resources.translate(key).data.cast() }
    }
    fn services(&self) -> Services {
        Services {
            context: self.raw(),
            call: Some(service),
        }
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
        unsafe {
            if (self.app.resources.path_exists)(cache.wire()) == 0 {
                (self.app.epub.path_mkdir)(cache.wire());
            }
            let mut view = MaybeUninit::uninit();
            let book = xp_sync_book_open(self.path.wire(), cache.wire(), view.as_mut_ptr())?;
            let view = view.assume_init();
            self.metadata
                .set([view.title, view.author].map(|text| Span {
                    data: text.data,
                    len: text.len,
                }));
            self.model.with(|m| m.book = Some(book));
            Some(book)
        }
    }
    fn release_book(&self) {
        if let Some(book) = self.model.with(|m| m.book.take()) {
            self.metadata.set([Span::new(b""); 2]);
            unsafe { xp_sync_book_close(book) }
        }
    }
    fn progress(&self) -> Progress {
        Progress {
            upload: Upload {
                path: Span::new(self.path.bytes()),
                spine: self.local.spine,
                page: self.local.page,
                pages: self.local.pages,
                paragraph: self.local.paragraph,
                has_paragraph: self.local.has_paragraph,
                write,
                extended,
                sidecar,
            },
            read,
            select,
        }
    }
    #[inline(never)]
    fn run(&self, upload: bool) {
        if self.running.replace(true) {
            return;
        }
        unsafe {
            let services = self.services();
            let http = &*(XP_READER_SYNC.http)();
            let guard = (!upload).then(|| guard_enter(http.radio, http.diagnostics));
            let opts = crate::sync::progress(self.pct);
            let progress = self.progress();
            if upload {
                xp_ui_koreader_upload(&opts, &services, &progress.upload)
            } else {
                xp_ui_koreader_sync(3, 0, &opts, &services, &progress);
            }
            self.release_scratch();
            if let Some(token) = guard {
                guard_exit(token, http.radio, http.diagnostics)
            }
        }
        self.running.set(false);
    }
    #[inline(never)]
    fn event(&self, event: u8) {
        let plugin = self.model.with(|m| m.state.plugin);
        if unsafe { xp_ui_koreader_sync(event, plugin, ptr::null(), &self.services(), ptr::null()) }
            == 2
        {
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
        self.event(0)
    }
    pub(in crate::app) fn joined(&self, cancelled: bool) {
        if self.screen != Screen::Progress {
            return self.auth_joined(cancelled);
        }
        self.event(if cancelled { 2 } else { 1 })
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
        self.app.navigate(abi::Launch::new(
            abi::READER,
            LaunchPayload::Reader(abi::ReaderLaunch {
                path: self.path.wire(),
                fast_initial: 0,
            }),
        ));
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
unsafe extern "C" fn service(raw: Io, op: Operation, a: u32, b: u32) -> u32 {
    let owner = &*raw.cast::<ManualSync>();
    let app = owner.app;

    use Operation::*;
    match op {
        Initialize => {
            (XP_READER_SYNC.orient)();
            if !owner.initialize() {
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
        HasCredentials => return (app.epub.has_sync_credentials)().into(),
        ActivateWifi => {
            owner.model.with(|m| m.state.wifi_activated = 1);
            return (app.epub.wifi_connected)().into();
        }
        DisableSleep => (app.epub.sync_disable_sleep)(),
        PluginProgress => owner.publish(Phase::Syncing as u8, 0, true),
        Publish => owner.publish(a as u8, b, false),
        Repaint => {
            if a == 2 {
                (app.epub.child_selection_physical.wait_paint)()
            } else {
                // The Wi-Fi pop requests an update after delivering the result.
                // Queue the choice with it so a fast renderer cannot paint twice.
                app.request(a != 0 && owner.model.with(|m| m.state.phase != Phase::Result as u8))
            }
        }
        MarkReturn => owner
            .model
            .with(|m| m.state.mark_return((app.runtime.now_ms)())),
        ReturnReader => owner.return_reader(),
        HashPrimary | HashAlternate => return owner.hash(matches!(op, HashAlternate)).into(),
        FetchPrimary => {
            let io = &mut *owner.exchange();
            if !crate::sync::clippings() {
                exchange::extensions(io.path.bytes(), io.document.bytes())
            }
            return io.original.fetch(io.document.bytes());
        }
        FetchAlternate => {
            let io = &mut *owner.exchange();
            let result = io.alternate.fetch(io.other.bytes());
            io.other = OwnedText::default();
            return result;
        }
        AdoptAlternate => (*owner.exchange()).adopt(),
        LoadBook => return owner.load_book().is_some().into(),
        ClipSync => return owner.extensions().into(),
        ReleaseBook => owner.release_book(),
        UploadSend => {
            let http = &*(XP_READER_SYNC.http)();
            let token = guard_enter(http.radio, http.diagnostics);
            let result = (*owner.exchange())
                .local
                .as_ref()
                .expect("prepared upload")
                .send();
            guard_exit(token, http.radio, http.diagnostics);
            return result;
        }
        RadioStop => (XP_READER_SYNC.stop)(),
        AuthRequest => return crate::sync::protocol::login(a != 0),
        JoinFailed | Diagnostic => {}
    }
    0
}
// Only the synchronous K2 adapters invoke these with the owner's stable address.
unsafe extern "C" fn write(raw: Io, rich: *const Rich, filename: *const Span) -> Io {
    let owner = &*raw.cast::<ManualSync>();
    owner.release_scratch();
    let io = &mut *owner.exchange();
    let local = io.local.insert(Local::default());
    local.document(io.document.bytes());
    local.write(owner.xpath.bytes(), owner.pct, rich.as_ref(), false);
    let Some(name) = filename.as_ref() else {
        return ptr::null_mut();
    };
    let book = owner.load_book();
    let [title, author] = owner.metadata.get();
    local.metadata(
        [
            exchange::bytes(*name),
            exchange::bytes(title),
            exchange::bytes(author),
        ],
        false,
    );
    book.map_or(ptr::null_mut(), NonNull::as_ptr)
}
unsafe extern "C" fn extended(raw: Io, fields: *const Metadata) {
    if let Some(m) = fields.as_ref() {
        let io = &mut *(*raw.cast::<ManualSync>()).exchange();
        if let Some(local) = io.local.as_mut() {
            local.extended(
                [
                    exchange::bytes(m.isbn),
                    exchange::bytes(m.asin),
                    exchange::bytes(m.series),
                ],
                (m.has_index != 0).then_some(m.index),
                false,
            );
        }
    }
}
unsafe extern "C" fn sidecar(raw: Io) {
    let io = &mut *(*raw.cast::<ManualSync>()).exchange();
    if let Some(local) = io.local.as_mut() {
        local.sidecar(io.path.bytes(), false)
    }
}
unsafe extern "C" fn read(raw: Io, alternate: u8, out: *mut Records) {
    let owner = &*raw.cast::<ManualSync>();
    (*out).book = owner.model.with(|m| m.book.unwrap().as_ptr());
    (*out).local = owner.local;
    let io = &*owner.exchange();
    (*out).primary = Exchange::record(owner.selected());
    if alternate != 0 {
        (*out).alternate = Exchange::record(&io.alternate)
    }
}
unsafe extern "C" fn select(raw: Io, _compared: u8, alternate: u8, position: *const Position) {
    let owner = &*raw.cast::<ManualSync>();
    owner.remote.set(*position);
    if alternate != 0 {
        (*owner.exchange()).adopt()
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
#[cfg(all(feature = "chapter-test", not(target_os = "none")))]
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
    assert_eq!(service(owner.raw(), Operation::ActivateWifi, 0, 0), 1);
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
