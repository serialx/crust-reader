#[cfg(not(test))]
#[path = "../settings/actions.rs"]
mod actions;
#[cfg(not(feature = "app-test"))]
pub(super) mod painted;
#[cfg(not(feature = "app-test"))]
pub(super) mod section;

use super::{abi, app, App, Owner, StableOwner, Transition};
use core::{
    alloc::Layout as Allocation,
    ffi::{c_void, CStr},
    fmt::Write,
};
use xp_core::{glyph::GlyphTarget, i18n::ids::*};
use xp_ui::{
    ffi::Paint,
    model::Input,
    scene::{Command, Rect, Refresh, Scene},
    settings::{
        root::{Commands, Host, Log, Memory, Resources},
        view::Layout,
    },
};
extern "C" {
    fn xp_settings_shell_metrics(facts: *mut xp_ui::utility::Facts, layout: *mut Layout);
    fn xp_settings_shell_theme_reload(change: bool);
}
// Band replay borrows the four labels at offset zero. Only the buffered
// renderer needs the theme and font metrics after scene construction.
#[repr(C)]
struct RemapCaptions {
    labels: [*const core::ffi::c_char; 4],
    fonts: [i32; 3],
    theme: u8,
    padding: i16,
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
    remap_captions: *const RemapCaptions,
    #[cfg(feature = "display-uc8253")]
    pub(super) preview: *mut super::status_preview::Preview,
    #[cfg(not(feature = "display-uc8253"))]
    preview: *mut c_void,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<PaintedList>() == 48);

pub(super) struct NativeMemory;
/// The record of a settings screen lies behind the commands of its picture.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
unsafe impl super::scene::shown_list::Record for xp_ui::settings::root::Commands<NativeMemory> {
    unsafe fn extent(this: *const Self) -> (*const u8, usize) {
        let bytes = (*this).allocation().size();
        ((*this).pointer().cast_const().cast(), bytes)
    }
}
unsafe impl Memory for NativeMemory {
    #[cfg(all(crust_shipping, feature = "display-uc8253"))]
    fn list_layout(commands: Allocation) -> Allocation {
        painted::recorded::storage(commands).0
    }
    fn allocate(layout: Allocation) -> *mut u8 {
        assert!(layout.align() <= core::mem::align_of::<usize>());
        let p = unsafe {
            (app().expect("settings App").resources.buffer_allocate)(
                abi::MEMORY_DEFAULT,
                layout.size(),
            )
        };
        if !p.is_null() {
            unsafe { p.write_bytes(0, layout.size()) };
        }
        p
    }
    unsafe fn release(p: *mut u8, _: Allocation) {
        unsafe { (app().expect("settings App").resources.buffer_release)(abi::MEMORY_DEFAULT, p) };
    }
}
use core::{cell::UnsafeCell, ptr};
use crust_app::{
    settings::section::Section,
    settings_widgets::root::{Frame, Model, Root},
};

pub(super) struct Settings {
    host: NativeHost,
    model: UnsafeCell<Model>,
    frame: UnsafeCell<Frame>,
    commands: UnsafeCell<Commands<NativeMemory>>,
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
fn text(value: &CStr) -> abi::Text {
    abi::Text::from_terminated(value.to_bytes_with_nul())
}
/// The settings root and File Transfer share the oriented list style.
#[inline(never)]
pub(super) fn sample_layout(out: &mut Layout) {
    let mut facts = core::mem::MaybeUninit::uninit();
    // SAFETY: The synchronous sampler initializes both outputs and retains neither.
    unsafe {
        xp_settings_shell_metrics(facts.as_mut_ptr(), out);
        out.compose_root(facts.assume_init_ref());
    }
}

unsafe impl Host for NativeHost {
    type Memory = NativeMemory;
    fn lock(&self) -> impl Drop + '_ {
        crust_platform::model_lock()
    }
    fn translate(&self, id: u16) -> &'static CStr {
        // I18n::get delegates to the immutable built-in Rust translation table.
        let value = unsafe { self.app.resources.translate(id) };
        if value.len == 0 {
            c""
        } else {
            unsafe { CStr::from_ptr(value.data.cast()) }
        }
    }
    fn layout(&self, out: &mut Layout) {
        sample_layout(out);
    }
    fn width(&self, value: &CStr, font: i32, style: u8) -> i32 {
        unsafe { self.app.resources.text_width(text(value), font, style) }
    }
    fn height(&self, value: &CStr, font: i32, style: u8, lines: u8, width: i16) -> i32 {
        i32::from(unsafe {
            self.app
                .resources
                .wrapped_height(text(value), font, width, style, lines)
        })
    }
    fn line(&self, font: i32) -> i32 {
        unsafe { self.app.resources.line_height(font) }
    }
    #[cfg(not(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    )))]
    type Painted<'a> = super::scene::Painted<'a>;
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    type Painted<'a> = super::startup::replay::menu::Painted;
    #[inline(never)]
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        resources: &mut impl Resources,
    ) -> Option<Self::Painted<'a>> {
        unsafe extern "C" fn valid<R: Resources>(p: *mut c_void, h: u32, g: u32) -> u8 {
            unsafe { &*p.cast::<R>() }.valid(h, g).into()
        }
        unsafe extern "C" fn paint<R: Resources>(
            p: *mut c_void,
            _: *const GlyphTarget,
            c: *const Command,
            clip: Rect,
        ) {
            unsafe { (&mut *p.cast::<R>()).paint(&*c, clip) };
        }
        fn bindings<R: Resources>(resources: &mut R) -> Paint {
            Paint {
                context: (resources as *mut R).cast(),
                clear: None,
                text: None,
                resource_valid: Some(valid::<R>),
                resource: Some(paint::<R>),
            }
        }
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        return unsafe {
            let (spare, labels) = command_tail(scene)?;
            super::startup::replay::menu::present(
                self.app,
                scene,
                super::startup::replay::menu::Operands {
                    network: None,
                    labels,
                },
                spare,
                &bindings(resources),
            )
        };
        #[cfg(not(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        )))]
        unsafe {
            super::scene::present(
                self.app.resources,
                super::scene::SimpleScreen::SettingsRoot,
                core::ptr::null(),
                scene,
                &bindings(resources),
                scene.refresh,
            )
        }
    }
    fn text(&self, command: &Command, clip: Rect, value: &CStr) {
        unsafe { self.app.resources.draw_text(command, clip, text(value)) };
    }
    fn chrome(&self, command: &Command, clip: Rect, _title: &CStr, icon: u8) {
        if icon == 0 {
            // The Rust list and the comparison presentation intercept the header on C3.
            #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
            unsafe {
                super::header::with_right_label(
                    command.rect,
                    text(_title),
                    text(super::startup::version()),
                )
            };
        } else {
            // The render lock covers the active plan or writable target.
            unsafe { super::icons::settings(icon, command.rect, clip, command.paint) };
        }
    }
    // Keep the footer label array off the shared header resource callback stack.
    #[cfg_attr(feature = "simple-band-compare", inline(never))]
    fn footer(&self) {
        let labels = [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN]
            .map(|id| abi::TerminatedText::from_cstr(self.translate(id)));
        unsafe { self.app.resources.draw_footer(&labels) };
    }
    fn refresh(&self, refresh: Refresh) {
        unsafe { (self.app.resources.refresh)(refresh as u8) };
    }
    fn request_update(&self) {
        self.app.request(false);
    }
    fn haptic(&self) {
        unsafe { (self.app.runtime.touch_feedback)(0) };
    }
    fn home(&self) {
        self.app.go_home(0, false);
    }
    fn theme_reload(&self) {
        unsafe { xp_settings_shell_theme_reload(false) };
    }
    #[inline(never)]
    fn log(&self, event: Log) {
        if matches!(event, Log::Enter | Log::Exit | Log::Scroll(_))
            && !super::epub::logging::compiled(0)
        {
            return;
        }
        let mut buffer = LogBuffer {
            bytes: [0; 80],
            len: 0,
        };
        let (level, tag, message) = match event {
            Log::Enter => (0, c"ACT", c"Entering activity: SettingsList"),
            Log::Exit => (0, c"ACT", c"Exiting activity: SettingsList"),
            Log::Build => (1, c"RUI", c"Cannot build scene in SettingsList"),
            Log::Paint => (1, c"RUI", c"Invalid scene in SettingsList"),
            Log::Arena(bytes) => {
                write!(&mut buffer, "Cannot allocate {bytes} command bytes")
                    .expect("bounded settings log");
                (1, c"RUI", buffer.message())
            }
            Log::Scroll(delta) => {
                write!(&mut buffer, "SettingsList swipe delta={delta} count=6")
                    .expect("bounded settings log");
                (0, c"LIST", buffer.message())
            }
        };
        unsafe { self.app.epub.log_line(level, text(tag), text(message)) };
    }
}
struct LogBuffer {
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
    fn message(&self) -> &CStr {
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
        let frame = ptr::addr_of_mut!((*out).frame).cast::<Frame>();
        // Both list states accept zero. Preparation overwrites snapshot
        // from the model and writes next before any successful publication.
        ptr::addr_of_mut!((*frame).labels).write([c""; 6]);
        ptr::addr_of_mut!((*out).commands).write(UnsafeCell::new(Commands::new()));
        Some(Owner::Settings(StableOwner::from(
            super::alloc::boxed::Box::from_raw(out),
        )))
    }
}
pub(super) fn facts() -> abi::LegacyFacts {
    abi::LegacyFacts {
        kind: abi::SETTINGS,
        ..unsafe { core::mem::zeroed() }
    }
}
#[inline(never)]
pub(super) fn enter(root: &Settings) {
    // Entry and exit exclude rendering.
    root.enter(unsafe { &mut *root.commands.get() });
}
#[inline(never)]
pub(super) fn input(root: &Settings, input: Input) {
    root.input(input);
}
#[inline(never)]
pub(super) fn render(root: &Settings) -> bool {
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    super::scene::shown_list::withdraw(root.commands.get());
    // RenderLock excludes preparation and teardown. Paint reads the
    // command tail only after the mutable preparation loan has ended.
    unsafe {
        let frame = &mut *root.frame.get();
        let Some(prepared) = root.prepare(frame, &mut *root.commands.get()) else {
            return false;
        };
        root.present(frame, &*root.commands.get(), prepared)
    }
}

#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(feature = "simple-band-compare")
))]
/// The free commands behind the scene, and the row labels.
#[inline(never)]
unsafe fn command_tail(
    scene: &Scene<'_>,
) -> Option<((*mut Command, usize), [*const core::ffi::c_char; 6])> {
    let super::Target::Settings(root) = super::app()?.signals.with(|state| state.target)? else {
        return None;
    };
    let root = root.as_ref();
    let arena = &*root.commands.get();
    let (commands, capacity) = (arena.pointer(), usize::from(arena.capacity()));
    let used = scene.commands.len();
    if commands.is_null() || commands.cast_const() != scene.commands.as_ptr() || used > capacity {
        return None;
    }
    let spare = (
        commands.add(used),
        super::startup::replay::menu::root_spare::<painted::recorded::Recorded>(capacity - used),
    );
    Some((spare, root.model(|m| m.labels.map(CStr::as_ptr))))
}

pub(super) fn exit(root: &Settings) {
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    super::scene::shown_list::withdraw(root.commands.get());
    root.exit(unsafe { &mut *root.commands.get() });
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
    let mut d: abi::DialogLaunch = unsafe { core::mem::zeroed() };
    d.kind = 1;
    d.name = abi::Text::from_bytes(b"SleepTimeoutInterval");
    d.interval = abi::DialogInterval {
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
