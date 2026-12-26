use super::{abi, app, App, Owner, StableOwner, Transition};
use core::{
    alloc::Layout as Allocation,
    cell::Cell,
    ffi::c_void,
    ptr::{self, NonNull},
};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    ffi::Paint,
    keyboard::{
        owner::{self, storage::Memory, Host, Lock, Resources},
        Layouts,
    },
    keyboard_view::{Layout, Metrics, PaintKey},
    model::{Input, TOUCH_RELEASED},
    scene::{Command, Rect, Refresh, Scene},
};

#[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
#[path = "keyboard_paint.rs"]
mod paint;

pub(super) use abi::KeyboardLaunch as Launch;
unsafe extern "C" {
    safe fn xp_keyboard_launch() -> *mut c_void;
    fn xp_keyboard_release_launch(activity: *mut c_void);
    safe fn xp_keyboard_layouts() -> Layouts;
    #[cfg(target_os = "none")]
    safe fn xp_keyboard_rounded() -> bool;
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    safe fn xp_keyboard_sides(theme: &mut u8, edge: &mut bool) -> i16;
    fn xp_keyboard_snapshot(
        activity: *mut c_void,
        layout: *mut Layout,
        configured: *mut u16,
        language: *mut u8,
    );
    fn xp_keyboard_text_lock(activity: *mut c_void, acquire: u8);
    #[cfg(any(
        not(target_os = "none"),
        not(feature = "band-only"),
        feature = "simple-band-compare"
    ))]
    fn xp_keyboard_chrome(
        activity: *mut c_void,
        command: *const Command,
        clip: Rect,
        title: abi::Text,
        labels: *const abi::Text,
    );
    #[cfg(any(feature = "app-test", test))]
    fn xp_keyboard_deliver(
        legacy: *const abi::Legacy,
        parent: *mut c_void,
        text: abi::Text,
        cancelled: u8,
    );
}

/// Front hints carry their four translated labels; other chrome ignores them.
unsafe fn chrome(
    resources: &abi::Resources,
    activity: *mut c_void,
    command: &Command,
    clip: Rect,
    title: &[u8],
) {
    use xp_core::i18n::ids::{STR_BACK, STR_DIR_LEFT, STR_DIR_RIGHT, STR_SELECT};
    #[cfg(any(
        not(target_os = "none"),
        not(feature = "band-only"),
        feature = "simple-band-compare"
    ))]
    let title = abi::Text::from_terminated(title);
    #[cfg(not(any(
        not(target_os = "none"),
        not(feature = "band-only"),
        feature = "simple-band-compare"
    )))]
    let _ = (activity, clip, title);
    // The band owner captures the header before drawing the keys.
    #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
    if command.resource == 1 {
        return super::header::reader(command.rect, title, false);
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    if command.resource == 3 {
        let (mut kind, mut edge) = (0, false);
        let width = xp_keyboard_sides(&mut kind, &mut edge);
        // SAFETY: live and copied leaves hold the renderer scope through this call.
        return crate::text_run::Run::paint_sides(
            paint::small_font(),
            kind,
            width,
            edge,
            |native| (super::text_paint::XP_APP_TEXT_FACTS.plan)(native),
        );
    }
    if command.resource != 2 {
        #[cfg(not(any(
            not(target_os = "none"),
            not(feature = "band-only"),
            feature = "simple-band-compare"
        )))]
        return;
        #[cfg(any(
            not(target_os = "none"),
            not(feature = "band-only"),
            feature = "simple-band-compare"
        ))]
        return xp_keyboard_chrome(activity, command, clip, title, core::ptr::null());
    }
    let labels =
        [STR_BACK, STR_SELECT, STR_DIR_LEFT, STR_DIR_RIGHT].map(|id| resources.translate(id));
    #[cfg(not(any(
        not(target_os = "none"),
        not(feature = "band-only"),
        feature = "simple-band-compare"
    )))]
    // SAFETY: both live and replay leaves borrow the active renderer and its clip.
    super::hints::paint(resources, &labels, None);
    #[cfg(any(
        not(target_os = "none"),
        not(feature = "band-only"),
        feature = "simple-band-compare"
    ))]
    xp_keyboard_chrome(activity, command, clip, title, labels.as_ptr());
}
// Live layout and image replay both borrow the current registry for each measurement.
// The view passes readable byte spans, including prefixes without a terminator.
fn metrics(resources: &'static abi::Resources) -> Metrics {
    unsafe extern "C" fn measure(
        context: *mut c_void,
        font: i32,
        data: *const u8,
        length: u32,
        mode: u8,
    ) -> i32 {
        let len = length as usize;
        if mode == 2 {
            let text = unsafe { core::slice::from_raw_parts(data, len) };
            return xp_core::bidi::detect_paragraph_level(text, 0, length as i32);
        }
        let resources = unsafe { &*context.cast::<abi::Resources>() };
        #[cfg(any(test, feature = "app-test"))]
        unsafe {
            // Host fixtures supply fixed-width fonts through the app resources.
            resources.text_width(abi::Text { data, len }, font, 0)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        unsafe {
            let provider = resources.text_provider();
            if mode == 1 {
                crate::textm::xp_native_advance(&provider, font, data, len, 0, 0, -1, 1)
            } else {
                crate::textm::xp_native_width(&provider, font, data, len, 0, -1)
            }
        }
    }
    unsafe extern "C" fn line(context: *mut c_void, font: i32) -> i32 {
        unsafe { (*context.cast::<abi::Resources>()).line_height(font) }
    }
    Metrics {
        context: ptr::from_ref(resources).cast_mut().cast(),
        measure: Some(measure),
        line_height: Some(line),
    }
}

#[test]
fn keyboard_metrics_use_full_spans_and_first_strong_direction() {
    use std::boxed::Box;
    let mut resources = super::test_resources::resources();
    unsafe extern "C" fn width(text: abi::Text, font: i32, style: u8) -> i32 {
        assert_eq!((font, style), (7, 0));
        text.len as i32 * 8
    }
    resources.text_width = width;
    let metrics = metrics(Box::leak(Box::new(resources)));
    let measure = |text: &[u8], mode| unsafe {
        metrics.measure.unwrap()(metrics.context, 7, text.as_ptr(), text.len() as u32, mode)
    };
    assert_eq!(measure(b"", 2), 0);
    assert_eq!(measure("  12 בa".as_bytes(), 2), 1);
    assert_eq!(measure("a\u{301}ב".as_bytes(), 2), 0);
    for mode in [0, 1] {
        assert_eq!(measure(b"a\0b", mode), 24);
    }
}

pub(super) struct NativeMemory;
unsafe impl Memory for NativeMemory {
    #[cfg(test)]
    fn owner(layout: Allocation) -> *mut u8 {
        super::keyboard_tests::allocate_shell(layout)
    }
    fn allocate(layout: Allocation) -> *mut u8 {
        // These POD buffers need at most native malloc alignment.
        assert!(layout.align() <= core::mem::align_of::<usize>());
        let pointer =
            unsafe { (app().expect("keyboard App").resources.buffer_allocate)(0, layout.size()) };
        if !pointer.is_null() {
            unsafe { pointer.write_bytes(0, layout.size()) };
        }
        pointer
    }
    unsafe fn release(pointer: *mut u8, _: Allocation) {
        unsafe { (app().expect("keyboard App").resources.buffer_release)(0, pointer) };
    }
}

pub(super) type Keyboard = owner::Keyboard<NativeHost>;
pub(super) type Result = owner::Result<NativeMemory>;
struct Pending {
    title: super::resources::Text,
    initial: super::resources::Text,
    maximum: usize,
    input_type: u8,
}
pub(super) struct NativeHost {
    app: &'static App,
    object: NonNull<c_void>,
    pending: Cell<Option<Pending>>,
}
impl Drop for NativeHost {
    fn drop(&mut self) {
        unsafe { xp_keyboard_release_launch(self.object.as_ptr()) };
    }
}
unsafe impl Host for NativeHost {
    type Memory = NativeMemory;
    fn lock(&self, kind: Lock) {
        unsafe {
            match kind {
                Lock::Text => xp_keyboard_text_lock(self.object.as_ptr(), 1),
                Lock::Model => (self.app.runtime.model_lock)(),
            }
        }
    }
    fn unlock(&self, kind: Lock) {
        unsafe {
            match kind {
                Lock::Text => xp_keyboard_text_lock(self.object.as_ptr(), 0),
                Lock::Model => (self.app.runtime.model_unlock)(),
            }
        }
    }
    fn settings(&self) -> (u16, u8) {
        let (mut configured, mut language) = (0, 0);
        unsafe {
            xp_keyboard_snapshot(
                self.object.as_ptr(),
                ptr::null_mut(),
                &mut configured,
                &mut language,
            )
        };
        (configured, language)
    }
    fn layout(&self) -> Layout {
        let mut layout = core::mem::MaybeUninit::uninit();
        // SAFETY: snapshot fills the complete layout during the lifetime of the hardware.
        let layout = unsafe {
            xp_keyboard_snapshot(
                self.object.as_ptr(),
                layout.as_mut_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            layout.assume_init()
        };
        #[cfg(target_os = "none")]
        let layout = {
            let mut live = layout;
            live.configure(xp_keyboard_rounded());
            live
        };
        layout
    }
    fn with_layouts<R>(&self, consume: impl FnOnce(&Layouts) -> R) -> R {
        consume(&xp_keyboard_layouts())
    }
    fn with_metrics<R>(&self, consume: impl FnOnce(&Metrics) -> R) -> R {
        consume(&metrics(self.app.resources))
    }
    #[cfg(not(all(
        feature = "display-uc8253",
        target_os = "none",
        not(any(feature = "app-test", feature = "simple-band-compare"))
    )))]
    type Painted<'a> = super::scene::Painted<'a>;
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(any(feature = "app-test", feature = "simple-band-compare"))
    ))]
    type Painted<'a> = super::scene::shown_list::Painted<'a>;
    #[inline(never)]
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        title: &[u8],
        resources: &mut impl Resources,
    ) -> Option<Self::Painted<'a>> {
        unsafe extern "C" fn valid<R: Resources>(
            context: *mut c_void,
            handle: u32,
            generation: u32,
        ) -> u8 {
            u8::from(unsafe { &mut *context.cast::<R>() }.valid(handle, generation))
        }
        unsafe extern "C" fn paint<R: Resources>(
            context: *mut c_void,
            _: *const GlyphTarget,
            command: *const Command,
            clip: Rect,
        ) {
            // SAFETY: bindings lends this exclusive resource and the scene lends
            // its current command for the same synchronous callback.
            let (resources, command) = unsafe { (&mut *context.cast::<R>(), &*command) };
            resources.paint(command, clip);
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
            target_os = "none",
            not(any(feature = "app-test", feature = "simple-band-compare"))
        ))]
        if let Some(update) =
            unsafe { replay::show(self.app, scene, title, resources, self.object.as_ptr()) }
        {
            return Some(super::scene::shown_list::Painted::Recorded { _loan: update });
        }
        let painted = unsafe {
            super::scene::present(
                self.app.resources,
                super::scene::SimpleScreen::Keyboard,
                title.as_ptr(),
                scene,
                &bindings(resources),
                // The recorder above refused, so this takes the complete frame buffer.
                Refresh::None,
            )
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(any(feature = "app-test", feature = "simple-band-compare"))
        ))]
        let painted = painted
            .map(|painted| super::scene::shown_list::Painted::Buffered { _painted: painted });
        painted
    }
    fn chrome(&self, command: &Command, clip: Rect, title: &[u8]) {
        unsafe {
            chrome(
                self.app.resources,
                self.object.as_ptr(),
                command,
                clip,
                title,
            )
        };
    }
    fn key(&self, command: &Command, key: &PaintKey, layout: u8, symbols: bool, mode_abc: bool) {
        #[cfg(all(not(test), any(not(feature = "app-test"), feature = "sd-font-catalog")))]
        unsafe {
            paint::key(self.app.resources, command, key, layout, symbols, mode_abc)
        };
        #[cfg(any(test, all(feature = "app-test", not(feature = "sd-font-catalog"))))]
        let _ = (command, key, layout, symbols, mode_abc);
    }
    fn text(&self, command: &Command, clip: Rect, terminated: &[u8]) {
        unsafe {
            self.app
                .resources
                .draw_text(command, clip, abi::Text::from_terminated(terminated))
        };
    }
    fn refresh(&self) {
        unsafe { (self.app.resources.refresh)(Refresh::Fast as u8) };
    }
    fn request_update(&self) {
        self.app.request(false);
    }
    fn haptic(&self, held: bool) {
        unsafe { (self.app.runtime.touch_feedback)(held.into()) };
    }
    #[inline(never)]
    fn error(&self, message: &'static str, bytes: u32) {
        // Only the two byte-count errors require formatting; no heap use on failure.
        let mut buffer = [0u8; 80];
        let message = match message {
            "Cannot build scene in %s" => b"Cannot build scene in KeyboardEntry\0".as_slice(),
            "Invalid scene in %s" => b"Invalid scene in KeyboardEntry\0".as_slice(),
            "Cannot allocate keyboard scene" => b"Cannot allocate keyboard scene\0".as_slice(),
            other => {
                let prefix = match other {
                    "Cannot allocate keyboard touch text: %u bytes" => {
                        b"Cannot allocate keyboard touch text: ".as_slice()
                    }
                    "Cannot grow keyboard text: %u bytes" => {
                        b"Cannot grow keyboard text: ".as_slice()
                    }
                    _ => unreachable!(),
                };
                buffer[..prefix.len()].copy_from_slice(prefix);
                let mut digits = [0; 10];
                let (mut number, mut start) = (bytes, digits.len());
                loop {
                    start -= 1;
                    digits[start] = b'0' + (number % 10) as u8;
                    number /= 10;
                    if number == 0 {
                        break;
                    }
                }
                let end = prefix.len() + digits.len() - start;
                buffer[prefix.len()..end].copy_from_slice(&digits[start..]);
                buffer[end..end + 6].copy_from_slice(b" bytes");
                &buffer[..end + 7]
            }
        };
        unsafe {
            self.app.epub.log_line(
                1,
                abi::Text::from_terminated(b"RUI\0"),
                abi::Text::from_terminated(message),
            )
        };
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
mod replay;

#[inline(never)]
pub(super) fn create(app: &'static App, descriptor: &Launch) -> Option<StableOwner<Keyboard>> {
    use super::resources::Text;
    let pending = Pending {
        title: Text::copy(unsafe { descriptor.title.bytes()? }).ok()?,
        initial: Text::copy(unsafe { descriptor.initial.bytes()? }).ok()?,
        maximum: descriptor.maximum,
        input_type: descriptor.input_type,
    };
    #[cfg(test)]
    let pending = {
        let mut pending = pending;
        super::keyboard_tests::fixture(descriptor, &mut pending.initial);
        pending
    };
    let object = NonNull::new(xp_keyboard_launch());
    Keyboard::try_shell(NativeHost {
        app,
        object: object?,
        pending: Cell::new(Some(pending)),
    })
    .map(StableOwner::from)
}
#[inline(never)]
pub(super) fn launch(descriptor: &Launch) -> bool {
    let Some(app) = app() else { return false };
    let Some(keyboard) = create(app, descriptor) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation
        .queue(Transition::Push(Owner::Keyboard(keyboard)));
    true
}
#[inline(never)]
pub(super) fn enter(keyboard: &Keyboard) -> bool {
    let Some(launch) = keyboard.host().pending.take() else {
        return false;
    };
    unsafe {
        super::dialog::xp_dialog_log(c"KeyboardEntry".as_ptr().cast(), 0, 0);
        keyboard.initialize(
            launch.title.bytes(),
            launch.initial.bytes(),
            launch.maximum,
            launch.input_type,
        )
    }
}
pub(super) fn exit(keyboard: &Keyboard) {
    keyboard.exit();
    unsafe { super::dialog::xp_dialog_log(c"KeyboardEntry".as_ptr().cast(), 1, 0) };
}
pub(super) fn facts(_: &Keyboard) -> abi::LegacyFacts {
    abi::LegacyFacts {
        kind: u8::MAX,
        reader: 0,
        remote_input: 0,
        prevent_sleep: 1,
        exclusive_storage: 0,
        skip_delay: 0,
        input_over_page: 0,
    }
}
#[inline(never)]
pub(super) fn input(keyboard: &Keyboard, input: Input) -> bool {
    let tap = (input.touch_flags & TOUCH_RELEASED != 0 && input.touch_x >= 0 && input.touch_y >= 0)
        .then_some((input.touch_x, input.touch_y));
    keyboard.input(input, tap);
    keyboard.has_result()
}
#[inline(never)]
pub(super) fn render(keyboard: &Keyboard) -> bool {
    keyboard.render()
}
#[inline(never)]
pub(super) fn input_complete(app: &App, keyboard: &Keyboard, frame: Input) {
    if input(keyboard, frame) {
        app.input.borrow_mut().reset();
        app.navigation.queue(Transition::Pop);
    }
}
/// # Safety
/// The target is valid on entry. The extraction borrow ends before consume,
/// which may destroy the owner.
#[inline(never)]
pub(super) unsafe fn with_result(
    keyboard: NonNull<Keyboard>,
    consume: impl FnOnce(super::ActivityResult),
) {
    // The continuation destroys the owner; end the extraction borrow first.
    let result = unsafe { keyboard.as_ref() }.take_result();
    consume(super::ActivityResult::Keyboard(result));
}
#[inline(never)]
pub(super) fn deliver(_app: &App, parent: super::Target, mut result: Option<Result>) {
    match parent {
        super::Target::ReaderChild { .. } => deliver_bookmarks(parent, &mut result),
        #[cfg(not(feature = "app-test"))]
        super::Target::KoSettings(owner) => {
            unsafe { owner.as_ref() }.returned(result.as_ref().and_then(Result::text))
        }
        super::Target::Wifi(wifi) => super::wifi::keyboard_returned(wifi, &mut result),
        #[cfg(any(feature = "app-test", test))]
        super::Target::Legacy(parent) | super::Target::SettingsSection(parent) => {
            deliver_native(_app, parent, &mut result)
        }
        _ => {}
    }
}
#[inline(never)]
fn deliver_bookmarks(parent: super::Target, result: &mut Option<Result>) {
    if let super::Target::ReaderChild { child, parent } = parent {
        unsafe { child.keyboard_returned(parent.as_ref(), result.take()) };
    }
}
#[cfg(any(feature = "app-test", test))]
#[inline(never)]
fn deliver_native(app: &App, parent: NonNull<c_void>, result: &mut Option<Result>) {
    let text = result.as_ref().and_then(Result::text);
    unsafe {
        xp_keyboard_deliver(
            app.legacy,
            parent.as_ptr(),
            abi::Text::from_bytes(text.unwrap_or(&[])),
            u8::from(text.is_none()),
        )
    };
}

/// # Safety
/// Loop-only. The descriptor and both spans are readable for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_app_keyboard_push(descriptor: *const Launch) -> u8 {
    unsafe { descriptor.as_ref() }.is_some_and(launch) as u8
}
