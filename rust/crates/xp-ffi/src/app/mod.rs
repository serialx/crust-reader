extern crate alloc;

pub(crate) mod abi;
#[allow(dead_code, unused_imports)]
mod bookmark_sync;
mod bookmarks;
#[cfg(not(feature = "app-test"))]
pub(crate) mod web_key;
// App-owned clipping storage shared by reader and retiring native callers.
pub(crate) mod ble_ports;
#[cfg(all(not(test), any(not(feature = "app-test"), feature = "chapter-test")))]
mod ble_settings;
#[allow(dead_code)]
mod clippings;
#[path = "clippings/facade.rs"]
mod clippings_facade;
pub(crate) use clippings_facade::move_web_book;

#[allow(dead_code)]
#[path = "clippings/native.rs"]
mod clippings_native;
#[allow(dead_code)]
#[path = "clippings/service.rs"]
mod clippings_service;
#[path = "clippings/wire.rs"]
mod clippings_wire;
#[cfg(not(all(feature = "band-only", target_os = "none")))]
mod cover_cache;
mod dialog;
mod driver;
mod epub;
#[cfg(feature = "usb-msc")]
mod usb;
#[cfg(feature = "display-uc8253")]
pub(crate) use epub::status_paint::prepared::recorded as status_preview;
#[cfg(not(feature = "app-test"))]
use epub::xtc;
#[cfg(feature = "app-test")]
pub(crate) use epub::xtc_fixture::XtcEffects;
#[cfg(not(feature = "app-test"))]
mod frontlight;
#[cfg(not(feature = "app-test"))]
mod reader_layout;
#[cfg(not(feature = "app-test"))]
mod startup;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none"
))]
pub(crate) use epub::reader_image_fingerprint;
#[cfg(not(feature = "app-test"))]
mod buttons;
#[cfg(all(
    not(test),
    not(feature = "band-only"),
    any(not(feature = "app-test"), feature = "sd-font-catalog")
))]
mod header;
#[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
mod hints;
mod home;
mod home_books;
pub(crate) mod home_library;
#[cfg_attr(
    any(test, feature = "app-test"),
    path = "../../../../test/home/platform.rs"
)]
mod home_platform;
mod home_text;
mod home_thumbnail;
mod icons;
mod input_ports;
mod keyboard;
#[cfg(not(feature = "app-test"))]
mod ko_settings;
mod koreader_view;
#[cfg(not(feature = "app-test"))]
mod network_layout;
pub(crate) mod theme_tokens;
// The Rust-only Home fixture omits the Recent store. LibraryOracle links both.
pub(crate) mod exchange;
#[cfg(not(test))]
mod library_list;
#[cfg(test)]
#[path = "library_list/tests.rs"]
mod library_list;
mod network_modes;
mod popup;
#[allow(dead_code)]
mod presentation_source;
#[cfg(feature = "display-uc8253")]
mod preview_page;
#[cfg(not(feature = "app-test"))]
mod qr;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
mod qr_plan;
pub(crate) mod resources;
mod result;
mod runtime_ports;
mod scene;
#[cfg(not(feature = "app-test"))]
mod screenshot;
mod session_log;
mod settings;
pub(crate) mod stable_owner;
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
mod status_glyphs;
mod sync;
#[cfg(test)]
mod test_resources;
mod text_fit;
#[cfg(not(feature = "app-test"))]
mod updates;
// The full host archive has the font catalog for pixel comparisons. The Home owner
// fixture includes this module with stub fonts and intercepts commands at text_draw.
#[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
pub(crate) mod text_paint;
mod wifi;
pub(crate) use wifi::push_sync_wifi;

use abi::LaunchPayload;
use alloc::{alloc::alloc, boxed::Box};
use core::{
    alloc::Layout,
    cell::{Cell, RefCell, UnsafeCell},
    ffi::c_void,
    ptr::NonNull,
};
#[cfg(not(feature = "app-test"))]
use epub::children::text::Owner as TextSettings;
use epub::children::{
    ChildTarget, Definition, DefinitionSession, Physical, ReaderChild, ReaderChildResult,
};
mod definition;
use stable_owner::StableOwner;
use sync::ModelCell;
use xp_ui::{
    app::{
        input::{Feedback, HomeAction, HomeBindings, HomeContact, HomeInput},
        Activity, Application, Services, Transition, TransitionKind,
    },
    home::activity::InputResult,
    home::{Action as HomeRoute, Menu},
};

#[derive(Clone, Copy)]
enum Target {
    Session(NonNull<dyn Session>),
    Home(NonNull<home::Home>),
    Keyboard(NonNull<keyboard::Keyboard>),
    NetworkModes(NonNull<network_modes::Modes>),
    Wifi(NonNull<wifi::Wifi>),
    #[cfg(not(feature = "app-test"))]
    Panel(NonNull<frontlight::Panel>),
    #[cfg(not(feature = "app-test"))]
    KoSettings(NonNull<ko_settings::Editor>),
    #[cfg(not(feature = "app-test"))]
    ManualSync(NonNull<epub::manual_sync::ManualSync>),
    #[cfg(not(feature = "app-test"))]
    Startup(NonNull<startup::Startup>),
    #[cfg(not(feature = "app-test"))]
    Sleep(NonNull<sleep_device::Screen>),
    Dialog(dialog::Target),
    Epub(NonNull<epub::EpubSession>),
    #[cfg(not(feature = "app-test"))]
    Xtc(NonNull<xtc::Session>),
    #[cfg(not(feature = "app-test"))]
    XtcChapters(NonNull<xtc::Chapters>),
    #[cfg(any(feature = "app-test", test))]
    Legacy(NonNull<c_void>),
    Definition(NonNull<DefinitionSession>),
    DefinitionClip(NonNull<epub::children::clip::Clip>),
    ReaderChild {
        child: ChildTarget,
        parent: NonNull<epub::EpubSession>,
    },
    #[cfg(not(feature = "app-test"))]
    TextSettings(NonNull<TextSettings>),
    Settings(NonNull<settings::Settings>),
    #[cfg(any(feature = "app-test", test))]
    SettingsSection(NonNull<c_void>),
}

enum ActivityResult {
    #[cfg(not(feature = "app-test"))]
    Panel(bool),
    Keyboard(Option<keyboard::Result>),
    Dialog(Option<dialog::Result>),
    #[cfg(not(feature = "app-test"))]
    XtcPage(Option<u32>),
    Dismissed,
    #[cfg(any(feature = "app-test", test))]
    Legacy(*const abi::XpAppResultView),
    Child(ChildResultSlot),
    LoanWifi(bool),
    #[allow(dead_code)]
    Closed,
    #[cfg(not(feature = "app-test"))]
    SyncWifi(bool),
    /// A catalog shell child closed after setResult(isCancelled).
    #[cfg(not(feature = "app-test"))]
    CatalogClosed(bool),
    #[cfg(not(any(feature = "app-test", test)))]
    NetworkMode(u8),
    #[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
    TransferWifi(NonNull<transfer::Network>),
    #[cfg(not(feature = "app-test"))]
    TextClosed,
    #[cfg(not(feature = "app-test"))]
    Firmware(Option<resources::Text>),
    SectionComplete,
}

// Valid only during with_result's synchronous continuation. Its outlined producer
// owns the slot after child destruction; delivery takes the payload exactly once.
struct ChildResultSlot(NonNull<Option<ReaderChildResult>>);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<ActivityResult>() <= 24);
impl ChildResultSlot {
    unsafe fn take(mut self) -> Option<ReaderChildResult> {
        unsafe { self.0.as_mut() }.take()
    }
}

#[inline(never)]
unsafe fn receive_child_result(child: ChildTarget, consume: impl FnOnce(ActivityResult)) {
    let mut result = unsafe { child.take_result() };
    consume(ActivityResult::Child(ChildResultSlot(NonNull::from(
        &mut result,
    ))));
}

// Sessions share lifecycle, never their model or rows.
// The render task can observe a published session during enter and input.
// Each screen must synchronize its own state and borrow the token only for paint.
trait Session: ControlScreen {
    fn facts(&self) -> abi::LegacyFacts;
    fn enter(&self, app: &App);
    fn input(&self, app: &App, input: xp_ui::model::Input);
    fn render(&self, token: &mut abi::RenderToken) -> bool;
    fn exit(&self);
    fn take_result(&self) -> ActivityResult;
    fn returned(&self, app: &App, result: ActivityResult);
    fn failed_push(&self);
}

impl Owner {
    /// # Safety
    /// Initialize every field without failing or unwinding. On allocation
    /// failure the uncalled closure drops its captured resources. The caller
    /// must serialize access or supply a task-safe session.
    #[allow(dead_code)]
    unsafe fn session<T: Session + 'static>(initialize: impl FnOnce(*mut T)) -> Option<Self> {
        let session: Box<dyn Session> = unsafe { stable_owner::allocate(initialize) }?;
        Some(Self::Session(StableOwner::from(session)))
    }
}

enum Owner {
    Session(StableOwner<dyn Session>),
    Definition(Definition),
    DefinitionClip(StableOwner<epub::children::clip::Clip>),
    Home(StableOwner<home::Home>),
    Keyboard(StableOwner<keyboard::Keyboard>),
    NetworkModes(StableOwner<network_modes::Modes>),
    Wifi(StableOwner<wifi::Wifi>),
    #[cfg(not(feature = "app-test"))]
    Panel(StableOwner<frontlight::Panel>),
    #[cfg(not(feature = "app-test"))]
    KoSettings(StableOwner<ko_settings::Editor>),
    #[cfg(not(feature = "app-test"))]
    ManualSync(StableOwner<epub::manual_sync::ManualSync>),
    #[cfg(not(feature = "app-test"))]
    Startup(StableOwner<startup::Startup>),
    #[cfg(not(feature = "app-test"))]
    Sleep(StableOwner<sleep_device::Screen>),
    Dialog(dialog::Owned),
    Epub(StableOwner<epub::EpubSession>),
    #[cfg(not(feature = "app-test"))]
    Xtc(StableOwner<xtc::Session>),
    #[cfg(not(feature = "app-test"))]
    XtcChapters(StableOwner<xtc::Chapters>),
    ReaderChild {
        child: ReaderChild,
        parent: NonNull<epub::EpubSession>,
    },
    #[cfg(any(feature = "app-test", test))]
    Legacy {
        object: NonNull<c_void>,
        services: &'static abi::Legacy,
        reader: bool,
        section: bool,
    },
    #[cfg(not(feature = "app-test"))]
    TextSettings(StableOwner<TextSettings>),
    Settings(StableOwner<settings::Settings>),
}

impl Activity for Owner {
    type Target = Target;
    // Keep the audited Application::drain frame within 96 bytes when reading the target.
    #[inline]
    fn target(&self) -> Target {
        match self {
            Self::Session(session) => Target::Session(session.pointer()),
            Self::Home(home) => Target::Home(home.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::Xtc(s) => Target::Xtc(s.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::XtcChapters(s) => Target::XtcChapters(s.pointer()),
            Self::Epub(epub) => Target::Epub(epub.pointer()),
            Self::Keyboard(keyboard) => Target::Keyboard(keyboard.pointer()),
            Self::NetworkModes(modes) => Target::NetworkModes(modes.pointer()),
            Self::Wifi(wifi) => Target::Wifi(wifi.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::Panel(panel) => Target::Panel(panel.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::KoSettings(s) => Target::KoSettings(s.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::ManualSync(s) => Target::ManualSync(s.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::Startup(s) => Target::Startup(s.pointer()),
            #[cfg(not(feature = "app-test"))]
            Self::Sleep(s) => Target::Sleep(s.pointer()),
            Self::Dialog(dialog) => Target::Dialog(dialog.target()),
            #[cfg(any(feature = "app-test", test))]
            Self::Legacy {
                object, section, ..
            } => {
                if *section {
                    Target::SettingsSection(*object)
                } else {
                    Target::Legacy(*object)
                }
            }
            #[cfg(not(feature = "app-test"))]
            Self::TextSettings(owner) => Target::TextSettings(owner.pointer()),
            Self::Settings(root) => Target::Settings(root.pointer()),
            Self::DefinitionClip(owner) => Target::DefinitionClip(owner.pointer()),
            Self::Definition(viewer) => Target::Definition(viewer.pointer()),
            Self::ReaderChild { child, parent } => Target::ReaderChild {
                child: child.target(),
                parent: *parent,
            },
        }
    }
    fn is_reader(&self) -> bool {
        #[cfg(any(feature = "app-test", test))]
        if matches!(self, Self::Legacy { reader: true, .. }) {
            return true;
        }
        #[cfg(not(feature = "app-test"))]
        if matches!(self, Self::Xtc(_)) {
            return true;
        }
        matches!(
            self,
            Self::Epub(_)
                | Self::DefinitionClip(_)
                | Self::ReaderChild {
                    child: ReaderChild::Clip(_),
                    ..
                }
        ) || matches!(self, Self::Dialog(dialog) if dialog.is_reader())
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        match self {
            Self::Session(_) => {}
            #[cfg(not(feature = "app-test"))]
            Self::Xtc(_) | Self::XtcChapters(_) => {}
            Self::Epub(epub) => epub.destroy_owned(),
            #[cfg(any(feature = "app-test", test))]
            Self::Legacy {
                object, services, ..
            } => unsafe { (services.destroy)(object.as_ptr()) },
            #[cfg(not(feature = "app-test"))]
            Self::Panel(_) => {}
            #[cfg(not(feature = "app-test"))]
            Self::KoSettings(_) | Self::ManualSync(_) => {}
            #[cfg(not(feature = "app-test"))]
            Self::TextSettings(_) | Self::Startup(_) | Self::Sleep(_) => {}
            Self::Home(_)
            | Self::Keyboard(_)
            | Self::NetworkModes(_)
            | Self::Wifi(_)
            | Self::Dialog(_)
            | Self::ReaderChild { .. }
            | Self::DefinitionClip(_)
            | Self::Definition(_)
            | Self::Settings(_) => {}
        }
    }
}

struct Signals {
    target: Option<Target>,
    visit: u32,
    painted_visit: u32,
    requested: bool,
}

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod column_damage;

struct App {
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    list_history: UnsafeCell<column_damage::Visit>,
    clippings: clippings_facade::ClippingService,
    navigation: Application<Owner>,
    input: RefCell<HomeInput>,
    driver: Cell<driver::State>,
    #[cfg(not(feature = "app-test"))]
    sleep_sync: RefCell<Option<epub::PendingSleep>>,
    signals: ModelCell<Signals>,
    home_cache: UnsafeCell<home::RenderCache>,
    #[cfg(any(feature = "app-test", test))]
    legacy: &'static abi::Legacy,
    epub: &'static epub::abi::XpEpubLeaves,
    #[cfg(feature = "app-test")]
    clipping_loaded_observer: Cell<Option<unsafe extern "C" fn(*const abi::Book, u8)>>,
    #[cfg(feature = "app-test")]
    clipping_unloaded_observer: Cell<Option<unsafe extern "C" fn()>>,
    #[cfg(feature = "app-test")]
    legacy_entry_fixture: Cell<Option<&'static epub::LegacyBookServices>>,
    child_drawing: Option<&'static Physical>,
    resources: &'static abi::Resources,
    runtime: &'static abi::Runtime,
}

struct Storage(UnsafeCell<Option<App>>);
// Init precedes task creation. Render uses the lifetime-locked target and Home cache;
// signals use the model critical section. Loop input polling precedes the render
// lock: paint must use synchronized publications instead of live input queries.
unsafe impl Sync for Storage {}
static APP: Storage = Storage(UnsafeCell::new(None));

fn app() -> Option<&'static App> {
    unsafe { &*APP.0.get() }.as_ref()
}

/// Draw one plugin message above the shown screen.
///
/// # Safety
/// The text has a zero byte after it and stays until return.
#[inline(always)]
pub(crate) unsafe fn plugin_message(text: abi::Text) {
    if let Some(app) = app() {
        app.resources.popup_draw(text);
    }
}

struct RenderGuard {
    token: *mut c_void,
    runtime: &'static abi::Runtime,
}
impl Drop for RenderGuard {
    fn drop(&mut self) {
        unsafe { (self.runtime.render_unlock)(self.token) };
    }
}

fn request_update() {
    if let Some(app) = app() {
        app.signals.with(|signals| signals.requested = true);
    }
}

impl App {
    #[inline(never)]
    unsafe fn deliver_child_result(&self, parent: Target, slot: ChildResultSlot) {
        let result = unsafe { slot.take() };
        match (parent, result) {
            (Target::Definition(parent), Some(ReaderChildResult::Clip(selected))) => unsafe {
                parent.as_ref().selection_result(
                    self.runtime,
                    self.epub,
                    selected.as_ref().map(|s| s.wire()).as_ref(),
                )
            },
            (Target::Epub(epub), Some(result)) => unsafe {
                epub.as_ref().deliver_reader_child(result)
            },
            (
                Target::ReaderChild {
                    child: child @ ChildTarget::Lookup(_),
                    ..
                },
                Some(ReaderChildResult::DefinitionClosed { cancelled }),
            ) => self.definition_returned(&child, cancelled),
            (
                Target::ReaderChild {
                    child: ChildTarget::Clippings(_),
                    ..
                },
                Some(ReaderChildResult::DefinitionClosed { .. }),
            ) => self.request(false),
            #[cfg(any(feature = "app-test", test))]
            (Target::Legacy(parent), Some(ReaderChildResult::DefinitionClosed { .. })) => unsafe {
                (self.legacy.deliver_result)(parent.as_ptr(), core::ptr::null())
            },
            _ => {}
        }
    }
    #[cfg(any(feature = "app-test", test))]
    fn legacy_facts(&self, target: NonNull<c_void>) -> abi::LegacyFacts {
        unsafe { (self.legacy.facts)(target.as_ptr(), 0, 0) }
    }

    fn skip_delay(&self) -> bool {
        match self.navigation.current() {
            Some(Target::Session(session)) => unsafe { session.as_ref() }.facts().skip_delay != 0,
            Some(Target::Epub(epub)) => unsafe { epub.as_ref() }.skip_loop_delay(),
            #[cfg(any(feature = "app-test", test))]
            Some(Target::Legacy(target) | Target::SettingsSection(target)) => unsafe {
                (self.legacy.facts)(target.as_ptr(), 1, 0).skip_delay != 0
            },
            _ => false,
        }
    }

    fn target_facts(&self) -> Option<abi::LegacyFacts> {
        match self.navigation.current()? {
            #[cfg(any(feature = "app-test", test))]
            Target::Legacy(target) | Target::SettingsSection(target) => {
                Some(self.legacy_facts(target))
            }
            Target::DefinitionClip(p) => Some(unsafe { ChildTarget::Clip(p).facts() }),
            Target::Definition(_) => Some(definition::facts()),
            #[cfg(not(feature = "app-test"))]
            Target::Xtc(s) => Some(unsafe { s.as_ref() }.facts(false)),
            #[cfg(not(feature = "app-test"))]
            Target::XtcChapters(_) => Some(xtc::Chapters::facts()),
            Target::Epub(epub) => Some(unsafe { epub.as_ref() }.app_facts(false)),
            Target::ReaderChild { child, .. } => Some(unsafe { child.facts() }),
            Target::Keyboard(keyboard) => Some(keyboard::facts(unsafe { keyboard.as_ref() })),
            #[cfg(not(feature = "app-test"))]
            Target::Panel(_) => Some(frontlight::facts()),
            #[cfg(not(feature = "app-test"))]
            Target::KoSettings(s) => Some(unsafe { s.as_ref() }.facts()),
            #[cfg(not(feature = "app-test"))]
            Target::ManualSync(s) => Some(unsafe { s.as_ref() }.facts()),
            #[cfg(not(feature = "app-test"))]
            Target::Startup(_) | Target::Sleep(_) => Some(startup::facts()),
            Target::Dialog(dialog) => Some(dialog.facts()),
            Target::NetworkModes(modes) => Some(network_modes::facts(modes)),
            Target::Wifi(wifi) => Some(wifi::facts(wifi)),
            Target::Session(session) => Some(unsafe { session.as_ref() }.facts()),
            Target::Home(_) => None,
            #[cfg(not(feature = "app-test"))]
            Target::TextSettings(_) => Some(settings::text_facts()),
            Target::Settings(_) => Some(settings::facts()),
        }
    }

    fn requested(&self) -> bool {
        self.signals.with(|signals| signals.requested)
    }

    fn request(&self, immediate: bool) {
        if immediate {
            unsafe { (self.runtime.notify_render)() };
        } else {
            request_update();
        }
    }

    fn flush_update(&self) {
        if self
            .signals
            .with(|signals| core::mem::replace(&mut signals.requested, false))
        {
            unsafe { (self.runtime.notify_render)() };
        }
    }

    fn new_home(&self, menu: u8, clean_initial: bool) -> Option<Owner> {
        let pointer = NonNull::new(
            unsafe { alloc(Layout::new::<home::Home>()) }
                .cast::<core::mem::MaybeUninit<home::Home>>(),
        )?;
        unsafe {
            home::Home::initialize(
                pointer.as_ptr().cast(),
                self.resources,
                self.runtime,
                request_update,
                menu,
                clean_initial,
            );
            let home = Box::from_raw(pointer.as_ptr()).assume_init();
            Some(Owner::Home(StableOwner::from(home)))
        }
    }

    #[cfg(any(feature = "app-test", test))]
    fn adopt_fixture(&self, object: *mut c_void) -> Option<Owner> {
        let object = NonNull::new(object)?;
        let facts = self.legacy_facts(object);
        if facts.kind == abi::NETWORK_MODE {
            return network_modes::create(object).map(Owner::NetworkModes);
        }
        let reader = facts.reader != 0;
        Some(Owner::Legacy {
            object,
            services: self.legacy,
            reader,
            section: false,
        })
    }

    fn create(&self, launch: &abi::Launch) -> Option<Owner> {
        #[cfg(feature = "usb-msc")]
        if launch.kind == abi::USB_DRIVE {
            return usb::create();
        }
        #[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
        if launch.kind == abi::FILE_TRANSFER {
            return transfer::create(false, unsafe { launch.value.transfer_join_network != 0 });
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::SLEEP {
            return sleep_device::create(unsafe { launch.value.sleep_from_timeout } != 0);
        }
        #[cfg(not(feature = "app-test"))]
        if matches!(launch.kind, abi::BOOT | abi::CRASH) {
            return startup::create(launch.kind);
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::OPDS_PICKER {
            return catalog::device::create(true, None);
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::OPDS {
            return catalog::opds::create(unsafe { launch.value.opds_server });
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::PLUGINS {
            return catalog::plugin_catalog();
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::LIBRARY {
            return library_list::session::create();
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::FILES {
            return files::device::create(files::Launch::Books(unsafe {
                launch.value.file_path.bytes()?
            }));
        }
        #[cfg(not(feature = "app-test"))]
        if launch.kind == abi::BITMAP {
            return viewer::device::create(unsafe { launch.value.bitmap_path.bytes()? });
        }
        if launch.kind == abi::FRONTLIGHT_PANEL {
            #[cfg(not(feature = "app-test"))]
            return frontlight::create(self);
            // Historical host fixtures inject arbitrary child results through Legacy.
            #[cfg(feature = "app-test")]
            return self.adopt_fixture(unsafe { (self.legacy.create)(launch) });
        }
        if launch.kind == abi::SETTINGS {
            return settings::create(app()?, unsafe { launch.value.settings_section });
        }
        if launch.kind == abi::SETTINGS_SECTION {
            #[cfg(feature = "app-test")]
            return settings::create_section(self, launch);
            #[cfg(not(feature = "app-test"))]
            return settings::section::create(
                app()?,
                unsafe { launch.value.settings_section },
                xp_ui::settings::section::rows::Group::Root,
                None,
            );
        }
        if matches!(launch.kind, abi::MESSAGE | abi::DIALOG) {
            return dialog::create_launch(launch);
        }
        if launch.kind == abi::READER {
            let reader = unsafe { launch.value.reader };
            let path = unsafe { reader.path.bytes() }?;
            if home_books::book_kind(path) == Some(abi::BOOK_XTC) {
                #[cfg(not(feature = "app-test"))]
                return xtc::Session::create(path, reader.fast_initial != 0);
                // The lifecycle fixture injects a synthetic native reader.
                #[cfg(feature = "app-test")]
                return self.adopt_fixture(unsafe { (self.legacy.create)(launch) });
            } else {
                #[cfg(feature = "app-test")]
                {
                    if let Some(fixture) = self.legacy_entry_fixture.get() {
                        return epub::EpubSession::try_owned_legacy_render(
                            path,
                            reader.fast_initial != 0,
                            self.epub,
                            self.runtime,
                            self.resources,
                            &fixture.section.page,
                            Some(fixture.children),
                        )
                        .map(StableOwner::from)
                        .map(Owner::Epub);
                    }
                    if let Some(Target::Epub(previous)) = self.navigation.current() {
                        let previous = unsafe { previous.as_ref() };
                        if let Some(fixture) = previous.legacy_book_fixture() {
                            return epub::EpubSession::try_owned_legacy(
                                path,
                                reader.fast_initial != 0,
                                self.epub,
                                self.runtime,
                                self.resources,
                                fixture,
                            )
                            .map(StableOwner::from)
                            .map(Owner::Epub);
                        }
                        if let Some(fixture) = previous.legacy_page_fixture() {
                            return epub::EpubSession::try_owned_legacy_render(
                                path,
                                reader.fast_initial != 0,
                                self.epub,
                                self.runtime,
                                self.resources,
                                fixture,
                                previous.legacy_child_fixture(),
                            )
                            .map(StableOwner::from)
                            .map(Owner::Epub);
                        }
                    }
                }
                return epub::EpubSession::try_owned(
                    path,
                    reader.fast_initial != 0,
                    self.epub,
                    self.runtime,
                    self.resources,
                )
                .map(StableOwner::from)
                .map(Owner::Epub);
            }
        }
        #[cfg(feature = "app-test")]
        if matches!(
            launch.kind,
            abi::FILES
                | abi::LIBRARY
                | abi::OPDS
                | abi::OPDS_PICKER
                | abi::PLUGINS
                | abi::FILE_TRANSFER
                | abi::BITMAP
                | abi::SLEEP
                | abi::MESSAGE
        ) {
            return self.adopt_fixture(unsafe { (self.legacy.create)(launch) });
        }
        None
    }

    fn replace(&self, owner: Owner) {
        self.input.borrow_mut().reset();
        self.navigation.replace(owner, self);
    }

    fn go_home(&self, mut menu: u8, clean_initial: bool) -> bool {
        if menu == 0 {
            if let Some(facts) = self.target_facts() {
                menu = match facts.kind {
                    abi::FILES => 1,
                    abi::LIBRARY => 2,
                    abi::OPDS | abi::PLUGINS => 3,
                    abi::FILE_TRANSFER => 4,
                    abi::SETTINGS => 5,
                    _ => 0,
                };
            }
        }
        let Some(owner) = self.new_home(menu, clean_initial) else {
            return false;
        };
        self.replace(owner);
        true
    }

    fn navigate(&self, mut launch: abi::Launch) -> bool {
        if launch.kind == abi::READER {
            let Some(path) = (unsafe { launch.value.reader.path.bytes() }) else {
                return false;
            };
            if path.is_empty() {
                launch = abi::Launch::new(
                    abi::FILES,
                    LaunchPayload::Files(abi::Text::from_bytes(b"/")),
                );
            } else if image_path(path) {
                launch = abi::Launch::new(
                    abi::BITMAP,
                    LaunchPayload::Bitmap(unsafe { launch.value.reader.path }),
                );
            }
        }
        if launch.kind == abi::OPDS_PICKER && unsafe { (self.resources.opds_count)() } == 1 {
            launch = abi::Launch::new(abi::OPDS, LaunchPayload::Opds(0));
        }
        let Some(owner) = self.create(&launch) else {
            return false;
        };
        self.replace(owner);
        true
    }

    fn settings(&self) -> abi::Settings {
        let mut settings = core::mem::MaybeUninit::uninit();
        unsafe {
            (self.runtime.loop_settings)(settings.as_mut_ptr());
            settings.assume_init()
        }
    }

    #[inline(never)]
    fn open_control_center(&self, swipe: bool, status_tap: bool, kind: Option<u8>) -> bool {
        if kind == Some(abi::FRONTLIGHT_PANEL) {
            return false;
        }
        let status_screen = matches!(
            kind,
            None | Some(abi::FILES | abi::SETTINGS | abi::NETWORK_MODE)
        );
        if !(swipe || status_tap && status_screen) {
            return false;
        }
        unsafe { (self.runtime.touch_feedback)(0) };
        if let Some(panel) = self.create(&abi::Launch::new(
            abi::FRONTLIGHT_PANEL,
            LaunchPayload::None,
        )) {
            self.input.borrow_mut().reset();
            self.navigation.queue(Transition::Push(panel));
        }
        true
    }

    #[optimize(speed)]
    fn activity_loop(&self) {
        // Radio shutdown can defer a transition after the outgoing activity released its resources.
        // USB must keep servicing its host until it relinquishes exclusive storage.
        if self.navigation.pending_kind() != TransitionKind::None
            && !self
                .target_facts()
                .is_some_and(|f| f.exclusive_storage != 0)
        {
            if self.navigation.drain(self) {
                self.flush_update();
            }
            return;
        }
        let full_buttons = match self.navigation.current() {
            Some(Target::Session(_)) => true,
            #[cfg(not(feature = "app-test"))]
            Some(
                Target::TextSettings(_)
                | Target::Panel(_)
                | Target::KoSettings(_)
                | Target::ManualSync(_),
            ) => true,
            Some(
                Target::Home(_)
                | Target::Keyboard(_)
                | Target::Dialog(_)
                | Target::NetworkModes(_)
                | Target::Settings(_),
            ) => true,
            Some(Target::Epub(epub)) => unsafe { epub.as_ref() }.waiting_for_index_memory(),
            Some(Target::ReaderChild { child, .. }) => !matches!(child, ChildTarget::Lookup(_)),
            _ => false,
        };
        let frame = self.snapshot(false, full_buttons, true);
        if frame.suppressed_release != 0 {
            return;
        }
        if let Some(target) = self.navigation.current() {
            let facts = match target {
                #[cfg(any(feature = "app-test", test))]
                Target::Legacy(target) | Target::SettingsSection(target) => {
                    Some(self.legacy_facts(target))
                }
                Target::DefinitionClip(p) => Some(unsafe { ChildTarget::Clip(p).facts() }),
                Target::Definition(target) => {
                    self.definition_input(
                        target,
                        frame.home_gesture != 0,
                        frame.light_panel_gesture != 0,
                    );
                    return;
                }
                #[cfg(not(feature = "app-test"))]
                Target::Xtc(s) => Some(unsafe { s.as_ref() }.facts(false)),
                #[cfg(not(feature = "app-test"))]
                Target::XtcChapters(_) => Some(xtc::Chapters::facts()),
                Target::Epub(epub) => Some(unsafe { epub.as_ref() }.app_facts(false)),
                Target::ReaderChild { child, .. } => Some(unsafe { child.facts() }),
                Target::Keyboard(keyboard) => Some(keyboard::facts(unsafe { keyboard.as_ref() })),
                #[cfg(not(feature = "app-test"))]
                Target::Panel(_) => Some(frontlight::facts()),
                #[cfg(not(feature = "app-test"))]
                Target::KoSettings(s) => Some(unsafe { s.as_ref() }.facts()),
                #[cfg(not(feature = "app-test"))]
                Target::ManualSync(s) => Some(unsafe { s.as_ref() }.facts()),
                #[cfg(not(feature = "app-test"))]
                Target::Startup(_) | Target::Sleep(_) => Some(startup::facts()),
                Target::Dialog(dialog) => Some(dialog.facts()),
                Target::NetworkModes(modes) => Some(network_modes::facts(modes)),
                Target::Wifi(wifi) => Some(wifi::facts(wifi)),
                Target::Session(session) => Some(unsafe { session.as_ref() }.facts()),
                Target::Home(_) => None,
                #[cfg(not(feature = "app-test"))]
                Target::TextSettings(_) => Some(settings::text_facts()),
                Target::Settings(_) => Some(settings::facts()),
            };
            if facts.is_some_and(|f| f.exclusive_storage != 0) {
                #[cfg(any(feature = "app-test", test))]
                if let Target::Legacy(target) | Target::SettingsSection(target) = target {
                    unsafe { (self.legacy.r#loop)(target.as_ptr()) };
                }
                #[cfg(feature = "usb-msc")]
                if let Target::Session(session) = target {
                    // During exclusive storage, Home is a cancel edge, never navigation.
                    let mut input = frame.input;
                    if frame.home_gesture != 0 {
                        input.pressed |= xp_ui::model::BACK;
                    }
                    unsafe { session.as_ref() }.input(self, input);
                }
                self.flush_update();
                return;
            }
            if frame.home_gesture != 0 {
                match target {
                    #[cfg(not(feature = "app-test"))]
                    Target::Panel(_) => {
                        frontlight::finish(self);
                        return;
                    }
                    #[cfg(any(feature = "app-test", test))]
                    Target::Legacy(target) | Target::SettingsSection(target) => {
                        if unsafe { (self.legacy.home_gesture)(target.as_ptr()) } == 0 {
                            self.go_home(0, false);
                        }
                        return;
                    }
                    #[cfg(not(feature = "app-test"))]
                    Target::KoSettings(_) | Target::ManualSync(_) => {
                        self.go_home(0, false);
                        return;
                    }
                    #[cfg(not(feature = "app-test"))]
                    Target::TextSettings(_) | Target::Startup(_) | Target::Sleep(_) => {
                        self.go_home(0, false);
                        return;
                    }
                    Target::Session(_) => {
                        self.go_home(0, false);
                        return;
                    }
                    #[cfg(not(feature = "app-test"))]
                    Target::Xtc(_) | Target::XtcChapters(_) => {
                        self.go_home(0, false);
                        return;
                    }
                    Target::Epub(_)
                    | Target::Keyboard(_)
                    | Target::Dialog(_)
                    | Target::Definition(_)
                    | Target::NetworkModes(_)
                    | Target::Wifi(_)
                    | Target::Settings(_) => {
                        self.go_home(0, false);
                        return;
                    }
                    Target::DefinitionClip(p) => {
                        self.definition_clip_input(p, frame.input, true);
                        return;
                    }
                    Target::ReaderChild {
                        child: child @ (ChildTarget::Menu(_) | ChildTarget::Clip(_)),
                        parent,
                    } => {
                        if unsafe { child.input(parent.as_ref(), frame.input, true) } {
                            self.input.borrow_mut().reset();
                            self.navigation.queue(Transition::Pop);
                        }
                        return;
                    }
                    Target::ReaderChild { .. } => {
                        self.go_home(0, false);
                        return;
                    }
                    Target::Home(_) => {}
                }
            }
            let swipe = frame.light_panel_gesture != 0;
            let status_tap = frame.status_bar_tap != 0;
            if (swipe || status_tap)
                && self.open_control_center(swipe, status_tap, facts.map(|f| f.kind))
            {
                return;
            }
            match target {
                #[cfg(any(feature = "app-test", test))]
                Target::Legacy(target) | Target::SettingsSection(target) => unsafe {
                    (self.legacy.r#loop)(target.as_ptr())
                },
                Target::DefinitionClip(p) => self.definition_clip_input(p, frame.input, false),
                Target::Definition(_) => unreachable!("Definition input already dispatched"),
                #[cfg(not(feature = "app-test"))]
                Target::Xtc(s) => unsafe { s.as_ref() }.input(self),
                #[cfg(not(feature = "app-test"))]
                Target::XtcChapters(s) => unsafe { s.as_ref() }.input(self),
                Target::Epub(epub) => {
                    let epub = unsafe { epub.as_ref() };
                    if full_buttons {
                        epub.retry_index_input(&frame.input);
                    } else {
                        epub.loop_reader();
                    }
                }
                #[cfg(not(feature = "app-test"))]
                Target::Panel(p) => unsafe { p.as_ref() }.input(self, frame.input),
                #[cfg(not(feature = "app-test"))]
                Target::KoSettings(s) => unsafe { s.as_ref() }.input(frame.input),
                #[cfg(not(feature = "app-test"))]
                Target::ManualSync(s) => unsafe { s.as_ref() }.input(frame.input),
                #[cfg(not(feature = "app-test"))]
                Target::Startup(s) => unsafe { s.as_ref() }.input(self),
                #[cfg(not(feature = "app-test"))]
                Target::Sleep(_) => {}
                Target::Session(session) => unsafe { session.as_ref() }.input(self, frame.input),
                Target::Dialog(dialog) => dialog.input(frame.input),
                Target::NetworkModes(modes) => network_modes::input(modes, frame.input),
                Target::Wifi(wifi) => wifi::poll(wifi),
                #[cfg(not(feature = "app-test"))]
                Target::TextSettings(owner) => {
                    if unsafe { owner.as_ref().input(frame.input) } {
                        self.input.borrow_mut().reset();
                        self.navigation.queue(Transition::Pop);
                    }
                }
                Target::Settings(root) => settings::input(unsafe { root.as_ref() }, frame.input),
                Target::Keyboard(keyboard) => {
                    keyboard::input_complete(self, unsafe { keyboard.as_ref() }, frame.input)
                }
                Target::ReaderChild { child, parent } => {
                    let mut input = frame.input;
                    if matches!(child, ChildTarget::Footnote(_)) {
                        // The second release of a double click must not follow the link.
                        input.released &= !xp_ui::model::POWER;
                        if self.input.borrow().power.frame.single {
                            input.released |= xp_ui::model::POWER;
                        }
                    }
                    if unsafe { child.input(parent.as_ref(), input, false) } {
                        self.input.borrow_mut().reset();
                        self.navigation.queue(Transition::Pop);
                    }
                }
                Target::Home(home) => match unsafe { home.as_ref() }.input(frame.input) {
                    InputResult::Idle => {}
                    InputResult::RetryPaint => self.request(false),
                    InputResult::Update(update) => {
                        if update.invalidate != 0 {
                            self.request(false);
                        }
                        if update.haptic {
                            unsafe { (self.runtime.touch_feedback)(0) };
                        }
                        match update.action {
                            Some(HomeRoute::Book(index)) => {
                                if let Some(path) = unsafe { home.as_ref().path(index.into()) } {
                                    self.navigate(abi::Launch::new(
                                        abi::READER,
                                        LaunchPayload::Reader(abi::ReaderLaunch {
                                            path,
                                            fast_initial: 0,
                                        }),
                                    ));
                                }
                            }
                            Some(HomeRoute::Menu(menu)) => {
                                let kind = match menu {
                                    Menu::Files => abi::FILES,
                                    Menu::Library => abi::LIBRARY,
                                    Menu::Opds => abi::OPDS_PICKER,
                                    Menu::Plugins => abi::PLUGINS,
                                    Menu::Transfer => abi::FILE_TRANSFER,
                                    Menu::Settings => abi::SETTINGS,
                                };
                                let payload = match menu {
                                    Menu::Files => LaunchPayload::Files(abi::Text::from_bytes(b"")),
                                    Menu::Library | Menu::Opds | Menu::Plugins => {
                                        LaunchPayload::None
                                    }
                                    Menu::Transfer => LaunchPayload::Transfer(0),
                                    Menu::Settings => LaunchPayload::Settings(6),
                                };
                                self.navigate(abi::Launch::new(kind, payload));
                            }
                            None => {}
                        }
                    }
                },
            }
        }
        if !self.navigation.drain(self) {
            return;
        }
        self.flush_update();
    }

    fn remote_click(&self, button: u8) -> bool {
        if button > 4
            || self.navigation.pending_kind() != TransitionKind::None
            || !self.target_facts().is_some_and(|f| f.remote_input != 0)
            || self.requested()
        {
            return false;
        }
        let token = unsafe { (self.runtime.render_try_lock)() };
        if token.is_null() {
            return false;
        }
        drop(RenderGuard {
            token,
            runtime: self.runtime,
        });
        unsafe { (self.runtime.input_remote_click)(button) != 0 }
    }

    fn forced_refresh(&self) -> bool {
        match self.navigation.current() {
            #[cfg(not(feature = "app-test"))]
            Some(Target::Xtc(s)) => unsafe { s.as_ref() }.force_refresh(),
            Some(Target::Epub(epub)) => unsafe { epub.as_ref() }.force_refresh(),
            #[cfg(any(feature = "app-test", test))]
            Some(Target::Legacy(target) | Target::SettingsSection(target)) => unsafe {
                (self.legacy.forced_refresh)(target.as_ptr()) != 0
            },
            _ => false,
        }
    }
}

impl App {
    #[inline(never)]
    fn definition_returned(&self, child: &ChildTarget, cancelled: bool) {
        let ChildTarget::Lookup(lookup) = child else {
            unreachable!()
        };
        unsafe { lookup.as_ref().definition_closed(cancelled) };
        self.input.borrow_mut().reset();
        self.navigation.queue(Transition::Pop);
    }

    #[inline(never)]
    fn definition_install_failed(&self, child: &ChildTarget) {
        let ChildTarget::Lookup(lookup) = child else {
            unreachable!()
        };
        unsafe {
            lookup
                .as_ref()
                .definition_install_failed((self.runtime.now_ms)())
        };
        self.request(false);
    }
}

/// One-based order of the native 24 and 32 pixel row masks. Opening a
/// reflowable book groups EPUB with text, but their list icons differ.
fn file_icon(name: &[u8]) -> u8 {
    use xp_core::book::residual::extension;

    if name.ends_with(b"/") {
        return 1;
    }
    match home_books::book_kind(name) {
        Some(abi::BOOK_REFLOWABLE) if !extension(name, b".epub") => 2,
        Some(_) => 4,
        None if image_path(name) => 3,
        None => 5,
    }
}

fn image_path(path: &[u8]) -> bool {
    [b".bmp".as_slice(), b".png", b".jpg", b".jpeg"]
        .iter()
        .any(|extension| {
            path.get(path.len().saturating_sub(extension.len())..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(extension))
        })
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
// Keep navigation cleanup off the synchronous sleep and render frames.
#[inline(never)]
fn finish_loading(app: &App) {
    unsafe {
        let _guard = ((app.runtime.render_owned_by_current_task_retire_p18)() == 0)
            .then(|| app.render_lock());
        epub::children::list_navigation::finish_loading();
    }
}

impl Services<Owner> for App {
    type RenderGuard = RenderGuard;
    type Result = ActivityResult;
    fn render_lock(&self) -> RenderGuard {
        RenderGuard {
            token: unsafe { (self.runtime.render_lock)() },
            runtime: self.runtime,
        }
    }
    #[inline(never)]
    fn before_screen_change(&self, reader: bool) -> bool {
        unsafe { self.runtime.ble_before_screen_change(u8::from(reader)) != 0 }
    }
    fn publish(&self, target: Option<Target>, visit: u32) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        unsafe {
            *self.list_history.get() = Default::default()
        };
        self.signals.with(|signals| {
            signals.target = target;
            signals.visit = visit;
        });
    }
    fn clear_header(&self) {
        unsafe { (self.runtime.header_back_clear)() };
    }
    #[optimize(speed)]
    fn enter(&self, target: Target) {
        match target {
            Target::Home(home) => unsafe { home.as_ref() }.enter(),
            #[cfg(not(feature = "app-test"))]
            Target::Panel(p) => unsafe { p.as_ref() }.enter(self),
            #[cfg(not(feature = "app-test"))]
            Target::KoSettings(s) => unsafe { s.as_ref() }.enter(),
            #[cfg(not(feature = "app-test"))]
            Target::ManualSync(s) => unsafe { s.as_ref() }.enter(),
            #[cfg(not(feature = "app-test"))]
            Target::Startup(s) => unsafe { s.as_ref() }.enter(self),
            #[cfg(not(feature = "app-test"))]
            Target::Sleep(s) => unsafe { s.as_ref() }.enter(self),
            Target::Session(session) => unsafe { session.as_ref() }.enter(self),
            Target::Dialog(dialog) => dialog.enter(),
            Target::NetworkModes(modes) => network_modes::enter(modes),
            Target::Wifi(wifi) => wifi::enter(wifi),
            #[cfg(not(feature = "app-test"))]
            Target::TextSettings(owner) => self.enter_text_settings(unsafe { owner.as_ref() }),
            Target::Settings(root) => settings::enter(unsafe { root.as_ref() }),
            Target::Keyboard(keyboard) => {
                if !keyboard::enter(unsafe { keyboard.as_ref() }) {
                    self.navigation.queue(Transition::Pop);
                }
            }
            Target::DefinitionClip(p) => self.definition_clip_enter(p),
            Target::Definition(target) => self.definition_enter(target),
            #[cfg(not(feature = "app-test"))]
            Target::Xtc(s) => unsafe { s.as_ref() }.enter(self),
            #[cfg(not(feature = "app-test"))]
            Target::XtcChapters(s) => unsafe { s.as_ref() }.enter(self),
            Target::Epub(epub) => unsafe { epub.as_ref() }.enter(),
            #[cfg(any(feature = "app-test", test))]
            Target::Legacy(target) | Target::SettingsSection(target) => unsafe {
                (self.legacy.enter)(target.as_ptr())
            },
            Target::ReaderChild { child, parent } => {
                let ready = unsafe {
                    child.enter(
                        parent.as_ref(),
                        self.child_drawing.expect("child drawing installed"),
                    )
                };
                if !ready {
                    self.navigation.queue(Transition::Pop);
                }
            }
        }
        // Synchronous entry, including a refused replacement, has no first render pending.
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if !self.requested() {
            finish_loading(self);
        }
    }
    fn suspend(&self, target: Target) {
        if let Target::Home(home) = target {
            unsafe { home.as_ref() }.release_masks();
        }
    }
    fn exit(&self, target: Target) {
        match target {
            Target::Home(home) => unsafe { home.as_ref().exit(&(*self.home_cache.get()).widths) },
            #[cfg(not(feature = "app-test"))]
            Target::Panel(p) => unsafe { p.as_ref() }.exit(self),
            #[cfg(not(feature = "app-test"))]
            Target::KoSettings(s) => unsafe { s.as_ref() }.exit(),
            #[cfg(not(feature = "app-test"))]
            Target::ManualSync(s) => unsafe { s.as_ref() }.exit(),
            #[cfg(not(feature = "app-test"))]
            Target::Startup(s) => unsafe { s.as_ref() }.exit(),
            #[cfg(not(feature = "app-test"))]
            Target::Sleep(_) => sleep_device::exit(),
            Target::Session(session) => unsafe { session.as_ref() }.exit(),
            Target::Dialog(dialog) => dialog.exit(),
            Target::NetworkModes(modes) => network_modes::exit(modes),
            Target::Wifi(wifi) => wifi::exit(wifi),
            #[cfg(not(feature = "app-test"))]
            Target::TextSettings(owner) => {
                unsafe { owner.as_ref().exit() };
                self.text_log(b"Exiting activity: TextSettings");
            }
            Target::Settings(root) => settings::exit(unsafe { root.as_ref() }),
            Target::Keyboard(keyboard) => keyboard::exit(unsafe { keyboard.as_ref() }),
            Target::DefinitionClip(p) => {
                ChildTarget::Clip(p).activity_log(self.epub, false);
                unsafe { p.as_ref().exit() };
            }
            Target::Definition(target) => self.definition_exit(target),
            #[cfg(not(feature = "app-test"))]
            Target::Xtc(s) => unsafe { s.as_ref() }.exit(self),
            #[cfg(not(feature = "app-test"))]
            Target::XtcChapters(s) => unsafe { s.as_ref() }.exit(self),
            Target::Epub(epub) => unsafe { epub.as_ref().exit_owned() },
            #[cfg(any(feature = "app-test", test))]
            Target::Legacy(target) | Target::SettingsSection(target) => unsafe {
                (self.legacy.exit)(target.as_ptr())
            },
            Target::ReaderChild { child, parent } => unsafe { child.exit(parent.as_ref()) },
        }
    }
    fn with_result(&self, target: Target, consume: impl FnOnce(ActivityResult)) {
        #[cfg(any(feature = "app-test", test))]
        unsafe extern "C" fn receive<F: FnOnce(*const abi::XpAppResultView)>(
            context: *mut c_void,
            result: *const abi::XpAppResultView,
        ) {
            let consume = unsafe { &mut *context.cast::<Option<F>>() };
            consume.take().expect("result continuation called twice")(result);
        }
        #[cfg(any(feature = "app-test", test))]
        fn invoke<F: FnOnce(*const abi::XpAppResultView)>(
            app: &App,
            target: NonNull<c_void>,
            consume: F,
        ) {
            let mut consume = Some(consume);
            unsafe {
                (app.legacy.with_result)(
                    target.as_ptr(),
                    receive::<F>,
                    (&mut consume as *mut Option<F>).cast(),
                );
            }
            assert!(consume.is_none(), "missing result continuation");
        }
        match target {
            #[cfg(not(feature = "app-test"))]
            Target::Panel(p) => consume(ActivityResult::Panel(unsafe { p.as_ref() }.cancelled())),
            #[cfg(not(feature = "app-test"))]
            Target::KoSettings(_) | Target::ManualSync(_) => consume(ActivityResult::Dismissed),
            #[cfg(not(feature = "app-test"))]
            Target::Startup(_) | Target::Sleep(_) => consume(ActivityResult::Dismissed),
            Target::Session(session) => {
                // End the borrow before the continuation destroys the session.
                let result = unsafe { session.as_ref() }.take_result();
                consume(result);
            }
            Target::Dialog(dialog) => dialog.with_result(consume),
            #[cfg(not(any(feature = "app-test", test)))]
            Target::NetworkModes(modes) => {
                consume(ActivityResult::NetworkMode(network_modes::result(modes)))
            }
            #[cfg(any(feature = "app-test", test))]
            Target::NetworkModes(modes) => {
                let object = network_modes::object(modes);
                invoke(self, object, |result| {
                    consume(ActivityResult::Legacy(result))
                });
            }
            Target::Wifi(wifi) => match wifi::result_source(wifi) {
                #[cfg(not(feature = "app-test"))]
                wifi::ResultSource::Sync { cancelled } => {
                    #[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
                    if !cancelled {
                        return wifi::transfer_result(wifi, consume);
                    }
                    consume(ActivityResult::SyncWifi(cancelled))
                }
                #[cfg(feature = "app-test")]
                wifi::ResultSource::Sync { cancelled } => {
                    consume(ActivityResult::Dialog(Some(if cancelled {
                        dialog::Result::Cancelled
                    } else {
                        dialog::Result::MessageDismissed
                    })))
                }
                wifi::ResultSource::Reader { cancelled } => {
                    consume(ActivityResult::LoanWifi(cancelled))
                }
            },
            #[cfg(not(feature = "app-test"))]
            Target::XtcChapters(s) => {
                consume(ActivityResult::XtcPage(unsafe { s.as_ref() }.result()))
            }
            #[cfg(not(feature = "app-test"))]
            Target::Xtc(_) => consume(ActivityResult::Dismissed),
            Target::Home(_) | Target::Epub(_) | Target::Settings(_) => {
                consume(ActivityResult::Dismissed)
            }
            Target::Keyboard(keyboard) => {
                // SAFETY: the current target is live; extraction ends before consume destroys it.
                unsafe { keyboard::with_result(keyboard, consume) }
            }
            #[cfg(any(feature = "app-test", test))]
            Target::Legacy(target) => invoke(self, target, |result| {
                consume(ActivityResult::Legacy(result))
            }),
            #[cfg(not(feature = "app-test"))]
            Target::TextSettings(_) => consume(ActivityResult::TextClosed),
            #[cfg(any(feature = "app-test", test))]
            Target::SettingsSection(target) => {
                invoke(self, target, |_| consume(ActivityResult::SectionComplete))
            }
            Target::DefinitionClip(p) => unsafe {
                receive_child_result(ChildTarget::Clip(p), consume)
            },
            Target::Definition(target) => definition::with_result(target, consume),
            Target::ReaderChild { child, .. } => unsafe { receive_child_result(child, consume) },
        }
    }
    // Keep dispatch out of each child result continuation, including Library.
    // Speed optimization keeps the parent/result tuple off the shared OPDS search stack.
    #[inline(never)]
    #[optimize(speed)]
    fn deliver_result(&self, parent: Target, result: ActivityResult) {
        match (parent, result) {
            #[cfg(not(feature = "app-test"))]
            (Target::Epub(epub), ActivityResult::TextClosed) => unsafe {
                epub.as_ref()
                    .deliver_reader_child(ReaderChildResult::TextClosed)
            },
            #[cfg(not(feature = "app-test"))]
            (
                Target::Session(session),
                result @ (ActivityResult::Firmware(_)
                | ActivityResult::Dismissed
                | ActivityResult::TextClosed
                | ActivityResult::SectionComplete),
            ) => unsafe { session.as_ref() }.returned(self, result),
            (Target::Settings(root), ActivityResult::SectionComplete) => {
                unsafe { root.as_ref() }.returned()
            }
            #[cfg(not(feature = "app-test"))]
            (parent, ActivityResult::Panel(cancelled)) => frontlight::deliver(parent, cancelled),
            (
                Target::Session(session),
                result @ (ActivityResult::Keyboard(_)
                | ActivityResult::Dialog(_)
                | ActivityResult::Closed),
            ) => unsafe { session.as_ref() }.returned(self, result),
            #[cfg(not(any(feature = "app-test", test)))]
            (Target::Session(session), result @ ActivityResult::NetworkMode(_)) => {
                unsafe { session.as_ref() }.returned(self, result)
            }
            #[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
            (Target::Session(session), result @ ActivityResult::TransferWifi(_)) => {
                unsafe { session.as_ref() }.returned(self, result)
            }
            // Catalog shell children: the Wi-Fi picker and setResult.
            #[cfg(not(feature = "app-test"))]
            (
                Target::Session(session),
                result @ (ActivityResult::SyncWifi(_) | ActivityResult::CatalogClosed(_)),
            ) => unsafe { session.as_ref() }.returned(self, result),
            (_, ActivityResult::Keyboard(result)) => keyboard::deliver(self, parent, result),
            #[cfg(any(feature = "app-test", test))]
            (_, ActivityResult::Dialog(result)) => dialog::deliver(self, parent, result),
            #[cfg(not(feature = "app-test"))]
            (Target::ManualSync(owner), ActivityResult::SyncWifi(cancelled)) => {
                unsafe { owner.as_ref() }.joined(cancelled)
            }
            #[cfg(not(feature = "app-test"))]
            (Target::Xtc(s), ActivityResult::XtcPage(Some(page))) => {
                unsafe { s.as_ref() }.jump(page)
            }
            (Target::Epub(epub), ActivityResult::LoanWifi(cancelled)) => unsafe {
                epub.as_ref().loan_returned(cancelled)
            },
            #[cfg(any(feature = "app-test", test))]
            (Target::Epub(epub), ActivityResult::Legacy(result)) => unsafe {
                epub.as_ref().child_result(result.as_ref())
            },
            (Target::Epub(epub), ActivityResult::Dismissed) => unsafe {
                epub.as_ref().child_result(None)
            },
            // Frozen generic pop fixture exercises the native result lifetime.
            #[cfg(feature = "app-test")]
            (Target::Definition(parent), ActivityResult::Legacy(result)) => {
                if let Some(view) =
                    unsafe { result.as_ref() }.filter(|r| r.kind == abi::RESULT_CLIPPING)
                {
                    unsafe {
                        parent.as_ref().selection_result(
                            self.runtime,
                            self.epub,
                            (view.cancelled == 0).then(|| &view.value.clipping),
                        )
                    };
                }
            }
            (parent, ActivityResult::Child(result)) => unsafe {
                self.deliver_child_result(parent, result)
            },
            #[cfg(any(feature = "app-test", test))]
            (
                Target::Legacy(parent) | Target::SettingsSection(parent),
                ActivityResult::Dismissed,
            ) => unsafe { (self.legacy.deliver_result)(parent.as_ptr(), core::ptr::null()) },
            #[cfg(any(feature = "app-test", test))]
            (
                Target::Legacy(parent) | Target::SettingsSection(parent),
                ActivityResult::Legacy(result),
            ) => {
                let original =
                    unsafe { result.as_ref() }.map_or(core::ptr::null(), |view| view.original);
                unsafe { (self.legacy.deliver_result)(parent.as_ptr(), original) };
            }
            _ => {}
        }
    }
    fn failed_push_dropped(&self) {
        match self.navigation.current() {
            Some(Target::Session(session)) => unsafe { session.as_ref() }.failed_push(),
            Some(Target::Definition(parent)) => self.definition_selection_failed(parent),
            _ => {}
        }
    }

    fn home(&self, after_reader: bool) -> Option<Owner> {
        self.new_home(0, cfg!(feature = "display-uc8279c-a4") && after_reader)
    }
    fn request_update(&self) {
        self.request(false);
    }
    fn missing_pop(&self) {
        unsafe { (self.runtime.diagnostic)(9, 0, 0) };
    }
    fn stack_allocation_failed(&self) {
        match self.navigation.current() {
            #[cfg(not(feature = "app-test"))]
            Some(Target::KoSettings(s)) => unsafe { s.as_ref() }.failed_push(),
            #[cfg(not(feature = "app-test"))]
            Some(Target::ManualSync(s)) => unsafe { s.as_ref() }.failed_push(),
            Some(Target::Epub(epub)) => unsafe { epub.as_ref().child_install_failed() },
            Some(Target::ReaderChild {
                child: child @ ChildTarget::Lookup(_),
                ..
            }) => self.definition_install_failed(&child),
            Some(Target::ReaderChild {
                child: ChildTarget::Clippings(_),
                ..
            }) => self.request(false),
            _ => {}
        }
        unsafe { (self.runtime.diagnostic)(2, 1, 0) };
    }
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    fn freeze_sleep_background(&self, incoming: Target) {
        #[cfg(not(feature = "app-test"))]
        if let Target::Sleep(sleep) = incoming {
            unsafe { sleep.as_ref() }.freeze(self);
        }
    }

    fn prepare_sleep(&self, target: Target) {
        match target {
            #[cfg(not(feature = "app-test"))]
            Target::Xtc(s) => unsafe { s.as_ref() }.flush(),
            #[cfg(not(feature = "app-test"))]
            Target::XtcChapters(_) => {}
            Target::Epub(epub) => unsafe { epub.as_ref() }.prepare_sleep(),
            #[cfg(any(feature = "app-test", test))]
            Target::Legacy(_) | Target::SettingsSection(_) => {}
            #[cfg(not(feature = "app-test"))]
            Target::Panel(_) => {}
            #[cfg(not(feature = "app-test"))]
            Target::KoSettings(_) | Target::ManualSync(_) => {}
            #[cfg(not(feature = "app-test"))]
            Target::TextSettings(_) | Target::Startup(_) | Target::Sleep(_) => {}
            Target::Session(_) => {}
            Target::Home(home) => unsafe { home.as_ref() }.release_masks(),
            Target::NetworkModes(_)
            | Target::Wifi(_)
            | Target::Keyboard(_)
            | Target::Dialog(_)
            | Target::ReaderChild { .. }
            | Target::DefinitionClip(_)
            | Target::Definition(_)
            | Target::Settings(_) => {}
        }
    }
}

#[optimize(speed)]
unsafe extern "C" fn facts() -> abi::Facts {
    let Some(app) = app() else {
        return unsafe { core::mem::zeroed() };
    };
    let pending = app.navigation.pending_kind() != TransitionKind::None;
    let current = app.navigation.current();
    let native = app.target_facts();
    let (visit, painted_visit) = app
        .signals
        .with(|signals| (signals.visit, signals.painted_visit));
    abi::Facts {
        visit,
        painted_visit,
        current_kind: native.map_or(255, |f| f.kind),
        pending: u8::from(pending),
        reader_in_stack: u8::from(app.navigation.has_reader()),
        foreground_reader: u8::from(!pending && native.is_some_and(|f| f.reader != 0)),
        remote_context: u8::from(!pending && native.is_some_and(|f| f.remote_input != 0)),
        foreground_home_shown: u8::from(
            !pending && matches!(current, Some(Target::Home(_))) && visit == painted_visit,
        ),
        prevent_sleep: native.map_or(0, |f| f.prevent_sleep),
        exclusive_storage: native.map_or(0, |f| f.exclusive_storage),
    }
}

#[optimize(speed)]
unsafe extern "C" fn home_action() -> u8 {
    app().map_or(HomeAction::Ignore as u8, |app| {
        app.input.borrow().action() as u8
    })
}

const EMPTY_SCREENSHOT: abi::Screenshot = abi::Screenshot {
    reader_type: 0,
    title: [0; 64],
    spine: -1,
    current_page: 0,
    total_pages: 0,
    progress_percent: 0,
    end_progress_percent: 0,
};

// Keep the snapshot out of the shared loop and render frames. Finish the
// metadata visit (including any native activity loan) before starting I/O.
#[inline(never)]
fn take_screenshot(runtime: &abi::Runtime) {
    unsafe extern "C" fn copy(context: *mut c_void, view: *const abi::Screenshot) {
        // The synchronous visitor borrows a live view and our distinct local slot.
        unsafe { *context.cast::<abi::Screenshot>() = *view };
    }

    let mut info = EMPTY_SCREENSHOT;
    // Both callers hold the render lock. Neither callback retains its arguments.
    unsafe {
        screenshot_info(copy, core::ptr::addr_of_mut!(info).cast());
        #[cfg(feature = "app-test")]
        (runtime.screenshot)(&info);
        #[cfg(not(feature = "app-test"))]
        if let Some(app) = app() {
            screenshot::take(runtime, app.resources, &mut info);
        }
    }
}

unsafe extern "C" fn screenshot_info(sink: abi::ScreenshotSink, context: *mut c_void) {
    if let Some(app) = app() {
        match app.navigation.current() {
            #[cfg(any(feature = "app-test", test))]
            Some(Target::Legacy(target) | Target::SettingsSection(target)) => {
                unsafe { (app.legacy.screenshot_info)(target.as_ptr(), sink, context) };
                return;
            }
            #[cfg(any(feature = "app-test", test))]
            Some(Target::NetworkModes(modes)) => {
                unsafe {
                    (app.legacy.screenshot_info)(
                        network_modes::object(modes).as_ptr(),
                        sink,
                        context,
                    )
                };
                return;
            }
            #[cfg(not(feature = "app-test"))]
            Some(Target::Xtc(s)) => {
                unsafe { sink(context, &s.as_ref().screenshot()) };
                return;
            }
            Some(Target::Epub(epub)) => {
                let info = unsafe { epub.as_ref() }.screenshot_info();
                unsafe { sink(context, &info) };
                return;
            }
            _ => {}
        }
    }
    unsafe { sink(context, &EMPTY_SCREENSHOT) };
}

/// # Safety
/// Called once before tasks start. Tables and all callbacks remain valid for the
/// application lifetime; compatibility is aligned writable storage.
#[no_mangle]
pub unsafe extern "C" fn xp_app_init(
    platform: *const abi::Platform,
    compatibility: *mut abi::Compatibility,
) -> abi::Status {
    if app().is_some() {
        return abi::WRONG_CONTEXT;
    }
    let (Some(platform), Some(compatibility)) = (unsafe { platform.as_ref() }, unsafe {
        compatibility.as_mut()
    }) else {
        return abi::INVALID;
    };
    #[cfg(any(feature = "app-test", test))]
    let Some(legacy) = (unsafe { platform.legacy.as_ref() }) else {
        return abi::INVALID;
    };
    let (Some(resources), Some(runtime), Some(epub)) = (
        unsafe { platform.resources.as_ref() },
        unsafe { platform.runtime.as_ref() },
        unsafe { platform.epub.as_ref() },
    ) else {
        return abi::INVALID;
    };
    let navigation = Application::new();
    let owner = App {
        clippings: clippings_service::Service::new(ModelCell::new(
            clippings_service::Phase::Idle,
            runtime,
        )),
        navigation,
        input: RefCell::new(HomeInput::default()),
        driver: Cell::new(driver::State::default()),
        #[cfg(not(feature = "app-test"))]
        sleep_sync: RefCell::new(None),
        signals: ModelCell::new(
            Signals {
                target: None,
                visit: 0,
                painted_visit: 0,
                requested: false,
            },
            runtime,
        ),
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        list_history: UnsafeCell::default(),
        home_cache: UnsafeCell::new(home::RenderCache::default()),
        #[cfg(feature = "app-test")]
        clipping_loaded_observer: Cell::new(None),
        #[cfg(feature = "app-test")]
        clipping_unloaded_observer: Cell::new(None),
        #[cfg(feature = "app-test")]
        legacy_entry_fixture: Cell::new(None),
        #[cfg(any(feature = "app-test", test))]
        legacy,
        epub,
        resources,
        runtime,
        child_drawing: Some(&epub.child_drawing),
    };
    if let Some(physical) = unsafe { epub.clipping_physical.as_ref() } {
        owner.clippings.install(|| {
            clippings_facade::NativeStore::try_new(clippings_native::Native {
                leaves: epub,
                resources,
                physical,
            })
        });
    }
    unsafe { *APP.0.get() = Some(owner) };
    *compatibility = abi::Compatibility {
        activity_facts: facts,
        home_action,
        screenshot_info,
    };
    abi::OK
}

#[no_mangle]
#[optimize(speed)]
pub extern "C" fn xp_app_loop() {
    if let Some(app) = app() {
        driver::run(app);
    }
}

/// # Safety
/// Token borrows the native RenderLock and power scope. The caller retains the
/// lock until return, except when a legacy render explicitly moves/unlocks it.
#[no_mangle]
pub unsafe extern "C" fn xp_app_render(token: *mut abi::RenderToken) {
    let (Some(app), Some(token)) = (app(), unsafe { token.as_mut() }) else {
        return;
    };
    let (target, visit) = app.signals.with(|signals| (signals.target, signals.visit));
    let painted = match target {
        Some(Target::Home(home)) => {
            unsafe { home.as_ref().render(&mut *app.home_cache.get()) }.is_some()
        }
        #[cfg(any(feature = "app-test", test))]
        Some(Target::Legacy(target) | Target::SettingsSection(target)) => {
            unsafe { (app.legacy.render)(target.as_ptr(), token) };
            true
        }
        Some(Target::DefinitionClip(p)) => unsafe { p.as_ref().render() },
        Some(Target::Definition(target)) => app.definition_render(target),
        #[cfg(not(feature = "app-test"))]
        Some(Target::Xtc(s)) => unsafe { s.as_ref() }.render(),
        #[cfg(not(feature = "app-test"))]
        Some(Target::XtcChapters(s)) => unsafe { s.as_ref() }.render(),
        Some(Target::Epub(epub)) => unsafe { epub.as_ref().render() },
        Some(Target::Keyboard(keyboard)) => keyboard::render(unsafe { keyboard.as_ref() }),
        #[cfg(not(feature = "app-test"))]
        Some(Target::Panel(p)) => unsafe { p.as_ref() }.render(app),
        #[cfg(not(feature = "app-test"))]
        Some(Target::KoSettings(s)) => {
            unsafe { s.as_ref() }.render();
            true
        }
        #[cfg(not(feature = "app-test"))]
        Some(Target::ManualSync(s)) => {
            unsafe { s.as_ref() }.render();
            true
        }
        #[cfg(not(feature = "app-test"))]
        Some(Target::Startup(s)) => unsafe { s.as_ref() }.render(app),
        #[cfg(not(feature = "app-test"))]
        Some(Target::Sleep(_)) => true,
        Some(Target::Session(session)) => unsafe { session.as_ref() }.render(token),
        Some(Target::Dialog(dialog)) => dialog.render(),
        Some(Target::NetworkModes(modes)) => network_modes::render(modes),
        Some(Target::Wifi(wifi)) => wifi::render(wifi),
        #[cfg(not(feature = "app-test"))]
        Some(Target::TextSettings(owner)) => unsafe { owner.as_ref().render() },
        Some(Target::Settings(root)) => settings::render(unsafe { root.as_ref() }),
        Some(Target::ReaderChild { child, parent }) => unsafe {
            child.render(
                parent.as_ref(),
                app.child_drawing.expect("child drawing installed"),
            )
        },
        None => false,
    };
    if painted {
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        finish_loading(app);
        app.signals.with(|signals| signals.painted_visit = visit);
    }
}

/// # Safety
/// Event is aligned and its tagged payload is valid for the call. Navigation and
/// input events run on the loop task; render may only request another frame.
#[no_mangle]
pub unsafe extern "C" fn xp_app_event(event: *const abi::Event) -> abi::EventResult {
    let (Some(app), Some(event)) = (app(), unsafe { event.as_ref() }) else {
        return abi::EVENT_INVALID;
    };
    let accepted = match event.kind {
        #[cfg(any(feature = "app-test", test))]
        abi::ADOPT_REPLACE | abi::ADOPT_PUSH => {
            let pointer = unsafe {
                if event.kind == abi::ADOPT_PUSH {
                    event.value.adopt_push
                } else {
                    event.value.adopt_replace
                }
            };
            let Some(owner) = app.adopt_fixture(pointer) else {
                return abi::REJECTED;
            };
            app.input.borrow_mut().reset();
            if event.kind == abi::ADOPT_PUSH {
                app.navigation.queue(Transition::Push(owner));
            } else {
                app.navigation.replace(owner, app);
            }
            true
        }
        #[cfg(not(feature = "app-test"))]
        abi::PICK_FIRMWARE => {
            let Some(owner) = files::device::create(files::Launch::PickFirmware) else {
                return abi::EVENT_OUT_OF_MEMORY;
            };
            app.input.borrow_mut().reset();
            app.navigation.queue(Transition::Push(owner));
            true
        }
        abi::POP => {
            app.input.borrow_mut().reset();
            app.navigation.queue(Transition::Pop);
            true
        }
        abi::HOME_REQUESTED => {
            let home = unsafe { event.value.home };
            app.go_home(home.menu, home.clean_initial != 0)
        }
        abi::NAVIGATE => app.navigate(unsafe { event.value.navigate }),
        abi::RENDER_REQUESTED => {
            app.request(unsafe { event.value.render_immediate } != 0);
            true
        }
        abi::SLEEP_REQUESTED => {
            let launch = abi::Launch::new(
                abi::SLEEP,
                LaunchPayload::Sleep(unsafe { event.value.sleep_from_timeout }),
            );
            let Some(owner) = app.create(&launch) else {
                return abi::EVENT_OUT_OF_MEMORY;
            };
            app.input.borrow_mut().reset();
            if app.navigation.current().is_some() {
                app.navigation.queue(Transition::Sleep(owner));
                app.navigation.drain(app);
            } else {
                app.navigation.replace(owner, app);
            }
            app.flush_update();
            true
        }
        abi::PREPARE_SLEEP => {
            app.navigation.prepare_sleep(app);
            true
        }
        abi::REMOTE_CLICK => app.remote_click(unsafe { event.value.remote_button }),
        abi::REMOTE_TURN | abi::REMOTE_SHORTCUT => {
            if app.navigation.pending_kind() != TransitionKind::None {
                return abi::REJECTED;
            }
            let Some(target) = app.navigation.current() else {
                return abi::REJECTED;
            };
            let facts = match target {
                #[cfg(any(feature = "app-test", test))]
                Target::Legacy(target) | Target::SettingsSection(target) => unsafe {
                    (app.legacy.facts)(target.as_ptr(), 0, 1)
                },
                #[cfg(not(feature = "app-test"))]
                Target::Panel(_) => return abi::REJECTED,
                #[cfg(not(feature = "app-test"))]
                Target::KoSettings(_) | Target::ManualSync(_) => return abi::REJECTED,
                #[cfg(not(feature = "app-test"))]
                Target::TextSettings(_) | Target::Startup(_) | Target::Sleep(_) => {
                    return abi::REJECTED
                }
                Target::Session(session) => unsafe { session.as_ref() }.facts(),
                Target::DefinitionClip(p) => unsafe { ChildTarget::Clip(p).facts() },
                Target::Definition(_) => definition::facts(),
                #[cfg(not(feature = "app-test"))]
                Target::Xtc(s) => unsafe { s.as_ref() }.facts(true),
                #[cfg(not(feature = "app-test"))]
                Target::XtcChapters(_) => xtc::Chapters::facts(),
                Target::Epub(epub) => unsafe { epub.as_ref() }.app_facts(true),
                Target::ReaderChild { child, .. } => unsafe { child.facts() },
                Target::Home(_)
                | Target::Keyboard(_)
                | Target::Dialog(_)
                | Target::NetworkModes(_)
                | Target::Wifi(_)
                | Target::Settings(_) => return abi::REJECTED,
            };
            if event.kind == abi::REMOTE_SHORTCUT {
                if facts.reader == 0 || facts.remote_input == 0 || facts.input_over_page != 0 {
                    return abi::REJECTED;
                }
                let token = unsafe { (app.runtime.render_try_lock)() };
                if token.is_null() {
                    return abi::REJECTED;
                }
                drop(RenderGuard {
                    token,
                    runtime: app.runtime,
                });
                match target {
                    #[cfg(not(feature = "app-test"))]
                    Target::Panel(_) => false,
                    #[cfg(not(feature = "app-test"))]
                    Target::Xtc(_) | Target::XtcChapters(_) => false,
                    #[cfg(not(feature = "app-test"))]
                    Target::KoSettings(_) | Target::ManualSync(_) => false,
                    #[cfg(not(feature = "app-test"))]
                    Target::TextSettings(_) | Target::Startup(_) | Target::Sleep(_) => false,
                    Target::Session(_) => false,
                    #[cfg(any(feature = "app-test", test))]
                    Target::Legacy(_) | Target::SettingsSection(_) => false,
                    Target::DefinitionClip(_) | Target::Definition(_) => false,
                    Target::Epub(epub) => unsafe { epub.as_ref() }
                        .dispatch_remote_shortcut(unsafe { event.value.reader_menu } != 0),
                    Target::Home(_)
                    | Target::NetworkModes(_)
                    | Target::Wifi(_)
                    | Target::Keyboard(_)
                    | Target::Dialog(_)
                    | Target::Settings(_)
                    | Target::ReaderChild { .. } => false,
                }
            } else {
                let turn = unsafe { event.value.remote_turn };
                if facts.remote_input == 0 {
                    return abi::REJECTED;
                }
                if facts.reader == 0 || facts.input_over_page != 0 {
                    turn.chapter == 0 && app.remote_click(if turn.forward != 0 { 3 } else { 4 })
                } else {
                    let token = unsafe { (app.runtime.render_try_lock)() };
                    if token.is_null() {
                        return abi::REJECTED;
                    }
                    drop(RenderGuard {
                        token,
                        runtime: app.runtime,
                    });
                    let turned = match target {
                        #[cfg(any(feature = "app-test", test))]
                        Target::Legacy(target) | Target::SettingsSection(target) => unsafe {
                            (app.legacy.reader_turn)(target.as_ptr(), turn.forward, turn.chapter)
                                != 0
                        },
                        #[cfg(not(feature = "app-test"))]
                        Target::Xtc(s) => {
                            unsafe { s.as_ref() }.remote(turn.forward != 0, turn.chapter != 0)
                        }
                        #[cfg(not(feature = "app-test"))]
                        Target::XtcChapters(_) => false,
                        Target::Epub(epub) => unsafe { epub.as_ref() }
                            .app_remote_turn(turn.forward != 0, turn.chapter != 0),
                        #[cfg(not(feature = "app-test"))]
                        Target::Panel(_) => false,
                        #[cfg(not(feature = "app-test"))]
                        Target::KoSettings(_) | Target::ManualSync(_) => false,
                        #[cfg(not(feature = "app-test"))]
                        Target::TextSettings(_) | Target::Startup(_) | Target::Sleep(_) => false,
                        Target::Session(_) => false,
                        Target::Home(_)
                        | Target::NetworkModes(_)
                        | Target::Wifi(_)
                        | Target::Keyboard(_)
                        | Target::Dialog(_)
                        | Target::ReaderChild { .. }
                        | Target::DefinitionClip(_)
                        | Target::Definition(_)
                        | Target::Settings(_) => false,
                    };
                    if turned {
                        app.request(false);
                    }
                    turned
                }
            }
        }
        abi::FORCED_REFRESH => {
            return if app.forced_refresh() {
                abi::ACCEPTED
            } else {
                abi::REJECTED
            }
        }
        abi::INPUT_POLLED => {
            app.input_polled(unsafe { event.value.defer_home } != 0);
            true
        }
        abi::RESET_HOME_INPUT => {
            app.input.borrow_mut().reset();
            true
        }
        abi::BOOT_INPUT_STATE => {
            let input = unsafe { event.value.boot_input };
            let mut state = app.driver.get();
            state.allow_sleep_at = input.allow_sleep_at;
            app.input
                .borrow_mut()
                .power
                .begin(input.power_held != 0, input.suppress_power != 0);
            app.driver.set(state);
            true
        }
        _ => return abi::EVENT_INVALID,
    };
    if accepted {
        abi::ACCEPTED
    } else {
        abi::REJECTED
    }
}

// Host-oracle entry points. Firmware builds never enable app-test.
#[cfg(feature = "app-test")]
mod probe {
    use super::*;

    #[no_mangle]
    pub unsafe extern "C" fn xp_app_test_install_definition(
        title: abi::Text,
        length: u32,
        fill: unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> u8,
        context: *mut c_void,
    ) -> u8 {
        let Some(app) = app() else { return 0 };
        let physical = &app.epub.child_selection_physical;
        let Some(owner) = (unsafe {
            Definition::try_plain(
                app.runtime,
                &physical.definition,
                title,
                length,
                fill,
                context,
            )
        }) else {
            return 0;
        };
        app.navigation
            .queue(Transition::Push(Owner::Definition(owner)));
        1
    }
    #[no_mangle]
    pub extern "C" fn xp_app_test_published_legacy() -> *mut c_void {
        app().map_or(core::ptr::null_mut(), |app| {
            app.signals.with(|signals| match signals.target {
                Some(Target::Legacy(pointer)) => pointer.as_ptr(),
                _ => core::ptr::null_mut(),
            })
        })
    }

    // Fixture installs physical leaves before any activity or render task exists.
    #[no_mangle]
    pub unsafe extern "C" fn xp_app_test_child_drawing(drawing: *const Physical) -> u8 {
        let Some(app) = (unsafe { &mut *APP.0.get() }).as_mut() else {
            return 0;
        };
        if app.navigation.current().is_some()
            || app.navigation.pending_kind() != TransitionKind::None
        {
            return 0;
        }
        app.child_drawing = unsafe { drawing.as_ref() };
        u8::from(app.child_drawing.is_some())
    }

    #[no_mangle]
    pub extern "C" fn xp_app_test_activity_loop() {
        if let Some(app) = app() {
            app.activity_loop();
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn xp_app_test_current_child(kind: *mut u8) -> *mut c_void {
        let Some(Target::ReaderChild { child, .. }) =
            app().and_then(|app| app.navigation.current())
        else {
            return core::ptr::null_mut();
        };
        let (tag, pointer) = match child {
            ChildTarget::Menu(p) => (1, p.as_ptr().cast()),
            ChildTarget::Chapters(p) => (2, p.as_ptr().cast()),
            ChildTarget::Percent(p) => (3, p.as_ptr().cast()),
            ChildTarget::Qr(p) => (4, p.as_ptr().cast()),
            ChildTarget::Footnote(p) => (5, p.as_ptr().cast()),
            ChildTarget::Lookup(p) => (6, p.as_ptr().cast()),
            ChildTarget::Clippings(p) => (7, p.as_ptr().cast()),
            ChildTarget::Bookmarks(p) => (8, p.as_ptr().cast()),
            ChildTarget::Clip(p) => (9, p.as_ptr().cast()),
        };
        if let Some(kind) = unsafe { kind.as_mut() } {
            *kind = tag;
        }
        pointer
    }

    #[no_mangle]
    pub extern "C" fn xp_app_test_drain() -> u8 {
        let Some(app) = app() else { return 0 };
        let drained = app.navigation.drain(app);
        app.flush_update();
        u8::from(drained)
    }

    // Host fixtures inject independently faulted physical resource tables.
    #[no_mangle]
    pub unsafe extern "C" fn xp_app_test_install_epub(
        path: abi::Text,
        fast_initial: u8,
        leaves: *const epub::abi::XpEpubLeaves,
    ) -> u8 {
        let (Some(app), Some(path), Some(leaves)) =
            (app(), unsafe { path.bytes() }, unsafe { leaves.as_ref() })
        else {
            return 0;
        };
        let Some(owner) = epub::EpubSession::try_owned(
            path,
            fast_initial != 0,
            leaves,
            app.runtime,
            app.resources,
        ) else {
            return 0;
        };
        app.replace(Owner::Epub(owner.into()));
        1
    }

    #[no_mangle]
    pub extern "C" fn xp_app_test_current_epub() -> *mut c_void {
        match app().and_then(|app| app.navigation.current()) {
            Some(Target::Epub(epub)) => epub.as_ptr().cast(),
            _ => core::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub extern "C" fn xp_app_test_published_epub() -> *mut c_void {
        app().map_or(core::ptr::null_mut(), |app| {
            app.signals.with(|signals| match signals.target {
                Some(Target::Epub(epub)) => epub.as_ptr().cast(),
                _ => core::ptr::null_mut(),
            })
        })
    }

    #[no_mangle]
    pub extern "C" fn xp_app_test_current_legacy() -> *mut c_void {
        match app().and_then(|app| app.navigation.current()) {
            Some(Target::Legacy(target) | Target::SettingsSection(target)) => target.as_ptr(),
            _ => core::ptr::null_mut(),
        }
    }
    #[no_mangle]
    pub extern "C" fn xp_app_test_is_home() -> u8 {
        u8::from(matches!(
            app().and_then(|app| app.navigation.current()),
            Some(Target::Home(_))
        ))
    }
    #[no_mangle]
    pub extern "C" fn xp_app_test_parent_count() -> usize {
        app().map_or(0, |app| app.navigation.parent_count())
    }
    #[no_mangle]
    pub extern "C" fn xp_app_test_pending_kind() -> u8 {
        match app().map_or(TransitionKind::None, |app| app.navigation.pending_kind()) {
            TransitionKind::None => 0,
            TransitionKind::Push => 1,
            TransitionKind::Pop => 2,
            TransitionKind::Replace => 3,
            TransitionKind::Sleep => 4,
        }
    }
}

#[cfg(test)]
mod keyboard_tests;

#[cfg(test)]
mod dialog_tests;

#[cfg(test)]
mod settings_tests;

#[cfg(test)]
mod home_tests;

#[cfg(test)]
mod home_test_allocator;

#[cfg(any(test, not(feature = "app-test")))]
mod files;
#[cfg(any(test, not(feature = "app-test")))]
mod row_presenter;
#[cfg(any(test, not(feature = "app-test")))]
mod viewer;
#[cfg(any(
    feature = "app-test",
    all(feature = "display-uc8253", target_os = "none")
))]
#[path = "viewer/page.rs"]
mod viewer_page;

#[cfg(feature = "serial-control")]
mod serial_control;

#[cfg(any(test, not(feature = "app-test")))]
mod catalog;

#[cfg(any(test, feature = "serial-control"))]
mod session_name;

// Only device control requires a name. Other builds keep the session vtable unchanged.
trait ControlScreen {
    #[cfg(all(feature = "serial-control", not(feature = "app-test")))]
    fn control_screen(&self) -> session_name::Screen;
}
#[cfg(any(not(feature = "serial-control"), feature = "app-test"))]
impl<T> ControlScreen for T {}

#[cfg(all(feature = "sd-font-catalog", not(feature = "app-test"), not(test)))]
pub(crate) mod web_services;

#[cfg(feature = "web-session-test")]
#[path = "../../../../../test/web_wire/resources.rs"]
pub(crate) mod web_services;
#[cfg(feature = "web-session-test")]
pub(crate) use web_services as web_key;

#[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
mod transfer;

#[cfg(not(any(feature = "app-test", test)))]
fn network_log(app: &App, message: &[u8]) {
    unsafe {
        app.epub.log_line(
            0,
            abi::Text::from_bytes(b"ACT"),
            abi::Text::from_bytes(message),
        )
    }
}

#[allow(dead_code)]
mod sleep;

#[cfg_attr(feature = "app-test", allow(dead_code, unused_imports))]
mod sleep_art;
#[cfg(not(feature = "app-test"))]
mod sleep_device;
#[cfg(feature = "app-test")]
#[path = "viewer/test_pack.rs"]
mod viewer_pack_test;
