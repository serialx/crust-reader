#[cfg(not(test))]
#[path = "../settings/actions.rs"]
mod actions;
#[cfg(not(feature = "app-test"))]
pub(super) mod painted;
#[cfg(not(feature = "app-test"))]
pub(super) mod section;

use super::{abi, App, Owner, StableOwner, Transition};
use core::{alloc::Layout as Allocation, ffi::CStr, fmt::Write};
use xp_core::i18n::ids::*;
use xp_ui::{
    model::Input,
    settings::root::{Commands, Host, Memory},
};
extern "C" {
    pub(super) fn xp_settings_shell_theme_reload(change: bool);
}

// Band replay borrows the four labels at offset zero. Only the buffered
// renderer needs the theme and font metrics after scene construction.
#[repr(C)]
pub(super) struct RemapCaptions {
    pub(super) labels: [*const core::ffi::c_char; 4],
    pub(super) fonts: [i32; 3],
    pub(super) theme: u8,
    pub(super) padding: i16,
}

// The native receipt holds this descriptor's address until command storage
// is forgotten. Footer entries are mapped in place on each band preparation.
#[repr(C)]
pub(in crate::app) struct PaintedList {
    pub commands: *mut xp_ui::scene::Command,
    pub rows: *const xp_ui::settings::settings_ffi::DataRow,
    pub title: *const core::ffi::c_char,
    trailing: *const core::ffi::c_char,
    pub footer: [*const core::ffi::c_char; 4],
    pub capacity: u16,
    pub count: u16,
    pub section: u8,
    remap_error: u8,
    pub(super) remap_captions: *const RemapCaptions,
    #[cfg(feature = "display-uc8253")]
    pub(super) preview: *mut super::status_preview::Preview,
    #[cfg(not(feature = "display-uc8253"))]
    preview: *mut core::ffi::c_void,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<PaintedList>() == 48);

pub(super) struct NativeMemory;
use core::{cell::UnsafeCell, ptr};
use crust_app::{
    settings::section::Section,
    settings_widgets::root::{Frame, Model, Root},
};

pub(super) struct Settings {
    host: NativeHost,
    model: UnsafeCell<Model>,
    paint: UnsafeCell<RootPaint>,
}

struct RootPaint {
    frame: Frame,
    commands: Commands<NativeMemory>,
}

impl Root for Settings {
    type Services = NativeHost;
    fn host(&self) -> &NativeHost {
        &self.host
    }
    fn model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
        let _guard = self.host.lock();
        // SAFETY: the model lock is held for the whole loan.
        f(unsafe { &mut *self.model.get() })
    }
    fn open_section(&self, section: Section) {
        let launch = abi::Launch::new(
            abi::SETTINGS_SECTION,
            abi::LaunchPayload::SettingsSection(section as u8),
        );
        let Some(owner) = self.host.app.create(&launch) else {
            return;
        };
        self.host.app.input.borrow_mut().reset();
        self.host.app.navigation.queue(Transition::Push(owner));
    }
}
pub(super) struct NativeHost {
    pub(super) app: &'static App,
}
/// The settings root and File Transfer share the oriented list style.
#[inline(never)]
pub(super) fn sample_layout(out: &mut xp_ui::settings::view::Layout) {
    let mut facts = xp_ui::utility::Facts::default();
    super::scene::list_host::sample(&mut facts, out);
    out.compose_root(&facts);
}

pub(super) struct LogBuffer {
    bytes: [u8; 80],
    len: usize,
}
impl Write for LogBuffer {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        let end = self.len + value.len();
        if end >= self.bytes.len() {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}
impl LogBuffer {
    pub(super) fn new() -> Self {
        Self {
            bytes: [0; 80],
            len: 0,
        }
    }
    pub(super) fn message(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.bytes[..=self.len]).expect("terminated settings log")
    }
}

#[inline(never)]
pub(super) fn create(app: &'static App, section: u8) -> Option<Owner> {
    if section > 6 {
        return None;
    }
    let out = NativeMemory::owner(Allocation::new::<Settings>()).cast::<Settings>();
    if out.is_null() {
        return None;
    }
    // SAFETY: owner supplies one fresh zeroed allocation. The layout and hit
    // fields accept zero. Initialize every reference before forming the Box.
    unsafe {
        ptr::addr_of_mut!((*out).host).write(NativeHost { app });
        ptr::addr_of_mut!((*out).model).write(UnsafeCell::new(Model::new(section).unwrap()));
        // Obtain the cell payload without borrowing the uninitialized frame.
        let paint = UnsafeCell::raw_get(ptr::addr_of_mut!((*out).paint));
        // Both list states accept zero. Preparation overwrites snapshot
        // from the model and writes next before any successful publication.
        ptr::addr_of_mut!((*paint).frame.labels).write([c""; 6]);
        ptr::addr_of_mut!((*paint).commands).write(Commands::new());
        Some(Owner::Settings(StableOwner::from(
            super::alloc::boxed::Box::from_raw(out),
        )))
    }
}
pub(super) fn facts() -> abi::LegacyFacts {
    abi::LegacyFacts {
        kind: abi::SETTINGS,
        reader: 0,
        remote_input: 0,
        prevent_sleep: 0,
        exclusive_storage: 0,
        skip_delay: 0,
        input_over_page: 0,
    }
}
#[inline(never)]
pub(super) fn enter(root: &Settings) {
    root.enter_with(|| {
        // SAFETY: entry is single-shot. Rendering rejects the unpublished owner.
        // This loan ends on return from reserve, before entered is published.
        root.reserve(unsafe { &mut (*root.paint.get()).commands }, 32)
    });
}
#[inline(never)]
pub(super) fn input(root: &Settings, input: Input) {
    root.input(input);
}
#[inline(never)]
pub(super) fn render(root: &Settings) -> bool {
    // RenderLock excludes exit throughout. Entry can overlap dispatch but
    // publishes admission only after releasing the command arena.
    if !root.admitted() {
        return false;
    }
    // SAFETY: after admission the one render task owns both fields under RenderLock.
    let RootPaint { frame, commands } = unsafe { &mut *root.paint.get() };
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    super::scene::shown_list::withdraw(&*commands);
    let Some(prepared) = root.prepare_admitted(frame, commands) else {
        return false;
    };
    root.present(frame, commands, prepared)
}

pub(super) fn exit(root: &Settings) {
    // SAFETY: the loop has returned from entry and owns RenderLock for teardown.
    let commands = unsafe { &mut (*root.paint.get()).commands };
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    super::scene::shown_list::withdraw(&*commands);
    root.exit(commands);
}

#[cfg(not(feature = "app-test"))]
pub(super) fn text_facts() -> abi::LegacyFacts {
    abi::LegacyFacts {
        kind: u8::MAX,
        ..facts()
    }
}

#[cfg(not(feature = "app-test"))]
impl App {
    pub(super) fn push_text_settings(&self, owner: StableOwner<super::TextSettings>) {
        self.input.borrow_mut().reset();
        self.navigation
            .queue(Transition::Push(Owner::TextSettings(owner)));
    }

    // Keep the visit's render guard off the shared entry path used by sleep.
    #[inline(never)]
    pub(super) fn enter_text_settings(&self, owner: &super::TextSettings) {
        use xp_ui::app::Services;
        self.text_log(b"Entering activity: TextSettings");
        let _guard = self.render_lock();
        if unsafe { owner.enter(0) } {
            self.request(false);
        } else {
            self.navigation.queue(Transition::Pop);
        }
    }

    pub(super) fn text_log(&self, message: &'static [u8]) {
        unsafe {
            if self.epub.log_on(0) != 0 {
                self.epub.log_line(
                    0,
                    abi::Text::from_bytes(b"ACT"),
                    abi::Text::from_bytes(message),
                );
            }
        }
    }
}

pub(super) fn sleep_timeout(minutes: u8, edge_buttons: bool) -> Option<Owner> {
    let empty = abi::Text {
        data: ptr::null(),
        len: 0,
    };
    let d = abi::DialogLaunch {
        kind: 1,
        style: 0,
        refresh: 0,
        message_font: 0,
        name: abi::Text::from_bytes(b"SleepTimeoutInterval"),
        heading: empty,
        body: empty,
        cancel: empty,
        confirm: empty,
        interval: abi::DialogInterval {
            title: STR_TIME_TO_SLEEP,
            format: STR_SLEEP_TIMER_VALUE_FORMAT,
            boundary: STR_SLEEP_NEVER,
            initial: minutes.into(),
            minimum: 1,
            maximum: 31,
            small_step: 1,
            large_step: 5,
            edge_buttons: edge_buttons.into(),
            reader: 0,
        },
    };
    super::dialog::create_launch(&abi::Launch::new(
        abi::DIALOG,
        abi::LaunchPayload::Dialog(&d),
    ))
}

// Existing edits continue even if writing the settings document fails.
#[cfg(not(feature = "app-test"))]
pub(in crate::app) fn save_edit() {
    crate::settings::save::save();
}
