use super::{abi, app, keyboard, App, StableOwner, Transition};
use core::{
    cell::Cell,
    ffi::{c_void, CStr},
    ptr::NonNull,
};
use xp_core::i18n::{self, ids};
use xp_ui::{
    ffi::Paint,
    model::{Input, TOUCH_RELEASED},
    network::{
        wifi_owner::{self, Host},
        wifi_physical::Physical,
        wifi_resources::Global,
    },
    scene::{Refresh, Scene},
};
extern "C" {
    static XP_WIFI_PHYSICAL: Physical;
}
pub(super) type Wifi = wifi_owner::Wifi<NativeHost>;
#[repr(C)]
pub(super) struct NativeHost {
    app: &'static App,
    object: NonNull<c_void>,
    adopted: Cell<bool>,
}
impl Drop for NativeHost {
    fn drop(&mut self) {
        if self.adopted.get() {
            unsafe { (self.app.legacy.destroy)(self.object.as_ptr()) };
        }
    }
}
impl NativeHost {
    fn facts(&self) -> abi::LegacyFacts {
        let facts = unsafe { (self.app.legacy.facts)(self.object.as_ptr(), 0, 0) };
        debug_assert_eq!(facts.kind, abi::WIFI);
        facts
    }
}
unsafe impl Host for NativeHost {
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
        self.object.as_ptr()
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
        unsafe { (self.app.legacy.enter)(self.object.as_ptr()) };
    }
    fn exit(&self) {
        unsafe { (self.app.legacy.exit)(self.object.as_ptr()) };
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
    type Painted<'a> = super::scene::Painted<'a>;
    #[inline(never)]
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        resources: &Paint,
        count_text: *const u8,
        refresh: Refresh,
    ) -> Option<Self::Painted<'a>> {
        // A Wi-Fi scene has no inline labels or hit arena. Keep this descriptor small on cold SD text routes.
        let view = xp_ui::ffi::SceneView {
            commands: scene.commands.as_ptr(),
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: scene.generation,
            command_count: scene.commands.len() as u16,
            text_len: 0,
            interaction_count: 0,
            refresh: scene.refresh as u8,
            reserved: 0,
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if refresh != Refresh::None {
            if let Some(bands) = unsafe {
                super::scene::try_bands(
                    scene,
                    super::scene::SimpleScreen::Wifi,
                    count_text,
                    0,
                    &view,
                    resources,
                )
            } {
                return Some(bands);
            }
        }
        let _ = (count_text, refresh);
        (unsafe { super::scene::paint(self.app.resources, &view, resources) } != 0)
            .then(super::scene::Painted::buffered)
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn keeps_visible_rows(p: &Self::Painted<'_>) -> bool {
        p.uses_bands()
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
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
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
        object: NonNull<c_void>,
        commands: *mut Command,
        count: &mut u16,
    ) -> *mut Wifi {
        let Some(app) = app() else {
            return core::ptr::null_mut();
        };
        let Some(view) = Wifi::try_new(NativeHost {
            app,
            object,
            adopted: Cell::new(false),
        }) else {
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
    unsafe extern "C" fn xp_wifi_capture_text(
        owner: &Wifi,
        out: *mut PresentedText,
    ) -> *mut c_void {
        if let Some(text) = owner.snapshot_text() {
            unsafe { out.write(text) };
            return owner.presentation_storage();
        }
        core::ptr::null_mut()
    }
    #[no_mangle]
    extern "C" fn xp_wifi_presented_commands(owner: &Wifi) -> *const Command {
        owner.presented_commands()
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
#[inline(never)]
pub(super) fn create(object: NonNull<c_void>) -> Option<StableOwner<Wifi>> {
    let owner = Wifi::try_new(NativeHost {
        app: app()?,
        object,
        adopted: Cell::new(false),
    })?;
    let owner = StableOwner::from(owner);
    owner.host().adopted.set(true);
    Some(owner)
}
#[inline(never)]
pub(super) fn object(target: NonNull<Wifi>) -> NonNull<c_void> {
    unsafe { target.as_ref() }.host().object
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
            fn xp_native_wifi_handoff(object: *mut c_void, slot: *mut c_void);
        }
        unsafe { xp_native_wifi_handoff(wifi.host().object(), wifi.presentation_storage()) };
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
    assert!(core::mem::size_of::<Wifi>() == 744);
    assert!(core::mem::align_of::<Wifi>() == 4);
};
#[cfg(test)]
pub(super) mod tests;
