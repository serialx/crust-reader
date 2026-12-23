use super::{abi, app, keyboard, App, StableOwner, Transition};
use core::{
    cell::Cell,
    ffi::{c_void, CStr},
    ptr::NonNull,
};
use xp_core::i18n::{self, ids};
use xp_ui::{
    ffi::{Paint, SceneView},
    model::{Input, TOUCH_RELEASED},
    network::{
        wifi_owner::{self, Host},
        wifi_physical::Physical,
        wifi_resources::Global,
    },
    scene::Refresh,
};
pub(super) mod paint;
extern "C" {
    pub(super) static XP_WIFI_PHYSICAL: Physical;
    static XP_WIFI_MUTEX: Mutex;
}
#[repr(C)]
struct Mutex {
    create: unsafe extern "C" fn() -> *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
}
#[derive(Clone, Copy, PartialEq)]
enum Child {
    Reader,
    Sync,
    Auth,
    Transfer,
    Calibre,
    Settings,
}
pub(super) type Wifi = wifi_owner::Wifi<NativeHost>;
pub(super) struct NativeHost {
    app: &'static App,
    mutex: NonNull<c_void>,
    child: Child,
    connected: Cell<Option<bool>>,
}
impl Drop for NativeHost {
    fn drop(&mut self) {
        unsafe { (XP_WIFI_MUTEX.destroy)(self.mutex.as_ptr()) };
    }
}
impl NativeHost {
    fn new(child: Child) -> Option<Self> {
        Some(Self {
            app: app()?,
            mutex: NonNull::new(unsafe { (XP_WIFI_MUTEX.create)() })?,
            child,
            connected: Cell::new(None),
        })
    }
    #[cfg(any(
        test,
        all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        )
    ))]
    fn handoff(&self) -> bool {
        match self.child {
            // Settings restarts after either result, but not when replaced mid-visit.
            Child::Settings => self.connected.get().is_some(),
            Child::Reader => self.connected.get() == Some(true),
            Child::Sync | Child::Calibre => self.connected.get() != Some(true),
            Child::Auth | Child::Transfer => false,
        }
    }
    fn log_activity(&self, message: &[u8]) {
        unsafe {
            (self.app.epub.log)(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(message),
            )
        };
    }
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::WIFI,
            prevent_sleep: 1,
            reader: 0,
            remote_input: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod replay;

// The scene stays borrowed through refresh and receipt relocation.
pub(super) struct Painted<'a> {
    _view: core::marker::PhantomData<&'a SceneView>,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    native: Option<NonNull<c_void>>,
}

unsafe impl Host for NativeHost {
    fn drain_plugins() {
        #[cfg(not(any(test, feature = "app-test")))]
        crate::plugin::drain::after_join();
    }
    fn save_settings() {
        #[cfg(not(any(test, feature = "app-test")))]
        crate::settings::save::save();
    }
    type Memory = Global;
    #[cfg(not(test))]
    type Store = crate::settings::wifi::Store;
    #[cfg(test)]
    type Store = Self;
    #[cfg(test)]
    fn allocate_owner(layout: core::alloc::Layout) -> *mut u8 {
        tests::allocate_owner(layout)
    }
    fn physical(&self) -> &Physical {
        unsafe { &XP_WIFI_PHYSICAL }
    }
    fn object(&self) -> *mut c_void {
        self.mutex.as_ptr()
    }
    fn allow_auto(&self) -> bool {
        self.child != Child::Settings
    }
    fn height(&self, text: &CStr, font: i32, bold: u8, lines: u8, width: i16) -> i32 {
        i32::from(unsafe {
            self.app.resources.wrapped_height(
                abi::Text::from_bytes(text.to_bytes()),
                font,
                width,
                bold,
                lines,
            )
        })
    }
    fn prepare_result(&self, connected: bool) {
        self.connected.set(Some(connected));
    }
    unsafe fn paint_label(
        &self,
        command: &xp_ui::scene::Command,
        clip: xp_ui::scene::Rect,
        data: &xp_ui::network::wifi_physical::PaintData,
    ) {
        paint::label(self, command, clip, data);
    }
    fn width(&self, text: &[u8], font: i32, bold: u8) -> i32 {
        unsafe {
            self.app
                .resources
                .text_width(abi::Text::from_bytes(text), font, bold)
        }
    }
    fn line(&self, font: i32) -> i32 {
        unsafe { self.app.resources.line_height(font) }
    }
    fn model_lock(&self) {
        unsafe { (self.app.runtime.model_lock)() };
    }
    fn model_unlock(&self) {
        unsafe { (self.app.runtime.model_unlock)() };
    }
    fn render_lock(&self) -> *mut c_void {
        unsafe { (self.app.runtime.render_lock)() }
    }
    fn render_unlock(&self, token: *mut c_void) {
        unsafe { (self.app.runtime.render_unlock)(token) };
    }
    fn enter(&self) {
        self.log_activity(b"Entering activity: WifiSelection");
    }
    fn exit(&self) {
        self.log_activity(b"Exiting activity: WifiSelection");
    }
    fn now(&self) -> u32 {
        unsafe { (self.app.runtime.now_ms)() }
    }
    fn delay(&self, ms: u32) {
        unsafe { (self.app.runtime.delay_ms)(ms) };
    }
    fn sample_input(&self, with_long_press: bool) -> (Input, bool) {
        let (mut x, mut y) = (0, 0);
        let long = with_long_press
            && unsafe { (self.app.epub.input_screen_point)(0, &mut x, &mut y) } != 0;
        let mut input = Input::default();
        unsafe { self.app.epub.input_snapshot(&mut input) };
        if long {
            input.touch_flags = TOUCH_RELEASED;
            input.touch_x = x as i16;
            input.touch_y = y as i16;
        }
        (input, long)
    }
    fn request_update(&self) {
        self.app.request(false);
    }
    fn haptic(&self, long: bool) {
        unsafe { (self.app.runtime.touch_feedback)(long.into()) };
    }
    fn complete(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    fn keyboard(&self, hidden: bool) -> bool {
        let language = self.screen_facts().language;
        let title = unsafe {
            CStr::from_ptr(i18n::get(
                language,
                if hidden {
                    ids::STR_ENTER_WIFI_SSID
                } else {
                    ids::STR_ENTER_WIFI_PASSWORD
                },
            ))
        }
        .to_bytes();
        keyboard::launch(&abi::KeyboardLaunch {
            title: abi::Text::from_bytes(title),
            initial: abi::Text::from_bytes(&[]),
            maximum: if hidden { 32 } else { 64 },
            input_type: 0,
        })
    }
    type Painted<'a> = Painted<'a>;
    #[inline(never)]
    unsafe fn paint<'a>(
        &self,
        view: &'a SceneView,
        resources: &Paint,
        count_text: *const u8,
        refresh: Refresh,
    ) -> Option<Self::Painted<'a>> {
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if refresh != Refresh::None {
            if let Some(native) = NonNull::new(replay::prepare(view, count_text, resources)) {
                return Some(Painted {
                    _view: core::marker::PhantomData,
                    native: Some(native),
                });
            }
        }
        let _ = (count_text, refresh);
        (unsafe { super::scene::paint(self.app.resources, view, resources) } != 0).then_some(
            Painted {
                _view: core::marker::PhantomData,
                #[cfg(all(
                    feature = "display-uc8253",
                    target_os = "none",
                    not(feature = "simple-band-compare")
                ))]
                native: None,
            },
        )
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn keeps_visible_rows(p: &Self::Painted<'_>) -> bool {
        p.native.is_some()
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn forget_presented(&self, slot: *mut c_void) {
        extern "C" {
            fn xp_native_wifi_forget(slot: *const c_void);
        }
        unsafe { xp_native_wifi_forget(slot) };
    }
    fn refresh(&self, refresh: Refresh) {
        unsafe { (self.app.resources.refresh)(refresh as u8) };
    }
}
// Text Settings still links the shared band presenter in comparison builds.
// Its Wi-Fi branch references these callbacks even with buffered Wi-Fi screens.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod present {
    use super::super::alloc::boxed::Box;
    use super::*;
    use xp_ui::{
        network::{wifi_owner::PresentedText, wifi_physical::PaintData},
        scene::Command,
    };
    type Origin = wifi_owner::SavedView<Global>;

    #[no_mangle]
    extern "C" fn xp_wifi_take_origin(owner: &Wifi, used: u16) -> *mut Origin {
        owner
            .take_saved_view(usize::from(used))
            .map_or(core::ptr::null_mut(), Box::into_raw)
    }

    #[no_mangle]
    unsafe extern "C" fn xp_wifi_release_origin(origin: *mut Origin) {
        unsafe { drop(Box::from_raw(origin)) };
    }

    #[no_mangle]
    unsafe extern "C" fn xp_wifi_rebuild_origin(
        origin: &Origin,
        text: &PresentedText,
        commands: *mut Command,
        count: &mut u16,
    ) -> *mut Wifi {
        // The temporary owner never enters Wi-Fi. It lends labels until freeze returns.
        let Some(view) = new_picker(Child::Settings) else {
            return core::ptr::null_mut();
        };
        let commands = unsafe { core::slice::from_raw_parts_mut(commands, usize::from(*count)) };
        let Some(used) = view.rebuild_saved_view(origin, text, commands) else {
            return core::ptr::null_mut();
        };
        *count = used as u16;
        Box::into_raw(view)
    }

    #[no_mangle]
    unsafe extern "C" fn xp_wifi_release_restored(view: *mut Wifi) {
        unsafe { drop(Box::from_raw(view)) };
    }

    #[no_mangle]
    unsafe extern "C" fn xp_wifi_presented_labels(
        owner: &Wifi,
        c: &Command,
        text: &PresentedText,
        out: *mut PaintData,
    ) -> bool {
        if let Some(data) = owner.labels(c, Some(text)) {
            unsafe { out.write(data) };
            return true;
        }
        false
    }
}
pub(super) fn settings_child() -> Option<super::Owner> {
    direct_child(Child::Settings)
}

#[cfg(feature = "app-test")]
#[no_mangle]
extern "C" fn xp_app_test_install_wifi(auto: bool) -> bool {
    let Some(app) = app() else { return false };
    let Some(owner) = (if auto { for_reader() } else { settings_child() }) else {
        return false;
    };
    app.navigation.replace(owner, app);
    true
}

/// CatalogActivity's Wi-Fi picker: SyncWifi(cancelled), no popup handoff.
#[cfg(not(feature = "app-test"))]
pub(super) fn catalog_child() -> Option<super::Owner> {
    direct_child(Child::Auth)
}
#[inline(never)]
pub(super) fn for_reader() -> Option<super::Owner> {
    direct_child(Child::Reader)
}

#[cfg(not(feature = "app-test"))]
pub(super) fn sync_child() -> Option<super::Owner> {
    direct_child(Child::Sync)
}

pub(crate) fn push_sync_wifi() {
    push_wifi(Child::Sync);
}
#[cfg(not(feature = "app-test"))]
pub(in crate::app) fn push_auth_wifi() -> bool {
    push_wifi(Child::Auth)
}
fn push_wifi(child: Child) -> bool {
    let Some(app) = app() else { return false };
    let Some(owner) = direct_child(child) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Push(owner));
    true
}

#[inline(never)]
fn new_picker(child: Child) -> Option<super::alloc::boxed::Box<Wifi>> {
    // try_new drops the host and its mutex even on allocation failure.
    Wifi::try_new(NativeHost::new(child)?)
}

fn direct_child(child: Child) -> Option<super::Owner> {
    let owner = new_picker(child)?;
    Some(super::Owner::Wifi(StableOwner::from(owner)))
}

#[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
pub(super) fn transfer(calibre: bool) -> Option<super::Owner> {
    direct_child(if calibre {
        Child::Calibre
    } else {
        Child::Transfer
    })
}

pub(super) enum ResultSource {
    Reader { cancelled: bool },
    Sync { cancelled: bool },
}
#[inline(never)]
pub(super) fn result_source(target: NonNull<Wifi>) -> ResultSource {
    let host = unsafe { target.as_ref() }.host();
    let cancelled = host.connected.get() != Some(true);
    if host.child == Child::Reader {
        ResultSource::Reader { cancelled }
    } else {
        ResultSource::Sync { cancelled }
    }
}
#[inline(never)]
pub(super) fn facts(target: NonNull<Wifi>) -> abi::LegacyFacts {
    unsafe { target.as_ref() }.host().facts()
}
#[inline(never)]
pub(super) fn enter(target: NonNull<Wifi>) {
    unsafe { target.as_ref() }.enter();
}
#[inline(never)]
pub(super) fn exit(target: NonNull<Wifi>) {
    let wifi = unsafe { target.as_ref() };
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    {
        extern "C" {
            fn xp_native_wifi_handoff(slot: *mut c_void, expected: super::scene::list::Replay);
        }
        if wifi.host().handoff() {
            unsafe { xp_native_wifi_handoff(wifi.presentation_storage(), replay::xp_wifi_replay) };
        }
    }
    wifi.exit();
}
#[inline(never)]
pub(super) fn poll(target: NonNull<Wifi>) {
    unsafe { target.as_ref() }.poll();
}
#[inline(never)]
pub(super) fn render(target: NonNull<Wifi>) -> bool {
    unsafe { target.as_ref() }.render()
}
#[inline(never)]
pub(super) fn keyboard_returned(target: NonNull<Wifi>, result: &mut Option<keyboard::Result>) {
    let result = result.take();
    #[cfg(test)]
    tests::received(target, result.as_ref().and_then(keyboard::Result::text));
    unsafe { target.as_ref() }.keyboard_returned(result.as_ref().and_then(keyboard::Result::text));
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<NativeHost>() == 12);
    assert!(core::mem::size_of::<Wifi>() == 748);
    assert!(core::mem::align_of::<Wifi>() == 4);
};
#[cfg(test)]
pub(super) mod tests;

#[cfg(all(feature = "sd-font-catalog", not(any(feature = "app-test", test))))]
pub(super) fn transfer_result(target: NonNull<Wifi>, consume: impl FnOnce(super::ActivityResult)) {
    let wifi = unsafe { target.as_ref() };
    let mut network = super::transfer::Network::default();
    if matches!(wifi.host().child, Child::Transfer | Child::Calibre) {
        wifi.connection(&mut network.ssid, &mut network.ip);
        consume(super::ActivityResult::TransferWifi(NonNull::from(
            &mut network,
        )));
    } else {
        consume(super::ActivityResult::SyncWifi(false));
    }
}
