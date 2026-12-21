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
extern "C" {
    fn xp_keyboard_launch() -> *mut c_void;
    fn xp_keyboard_release_launch(activity: *mut c_void);
    fn xp_keyboard_layouts() -> Layouts;
    fn xp_keyboard_snapshot(
        activity: *mut c_void,
        layout: *mut Layout,
        configured: *mut u16,
        language: *mut u8,
    );
    fn xp_keyboard_text_lock(activity: *mut c_void, acquire: u8);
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
    let title = abi::Text::from_terminated(title);
    // The band owner captures the header before drawing the keys.
    #[cfg(not(any(test, feature = "app-test", feature = "band-only")))]
    if command.resource == 1 {
        return unsafe { super::header::reader(command.rect, title, false) };
    }
    if command.resource != 2 {
        return unsafe { xp_keyboard_chrome(activity, command, clip, title, core::ptr::null()) };
    }
    let labels = [STR_BACK, STR_SELECT, STR_DIR_LEFT, STR_DIR_RIGHT]
        .map(|id| unsafe { resources.translate(id) });
    unsafe { xp_keyboard_chrome(activity, command, clip, title, labels.as_ptr()) }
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
        unsafe {
            xp_keyboard_snapshot(
                self.object.as_ptr(),
                layout.as_mut_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            layout.assume_init()
        }
    }
    fn with_layouts<R>(&self, consume: impl FnOnce(&Layouts) -> R) -> R {
        consume(&unsafe { xp_keyboard_layouts() })
    }
    fn with_metrics<R>(&self, consume: impl FnOnce(&Metrics) -> R) -> R {
        consume(&metrics(self.app.resources))
    }
    type Painted<'a> = super::scene::Painted<'a>;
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
            unsafe { &mut *context.cast::<R>() }.paint(unsafe { &*command }, clip);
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
        unsafe {
            super::scene::present_with_owner(
                self.app.resources,
                super::scene::SimpleScreen::Keyboard,
                title.as_ptr(),
                scene,
                &bindings(resources),
                scene.refresh,
                self.object.as_ptr(),
            )
        }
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
            (self.app.epub.log)(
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
    not(feature = "app-test")
))]
mod replay {
    extern crate alloc;
    use super::*;
    use alloc::boxed::Box;
    use xp_ui::{
        ffi::SceneView,
        keyboard::owner::{KeyPainter, KeyboardImage},
    };

    struct Painter(&'static abi::Resources);
    impl KeyPainter for Painter {
        fn draw_chrome(&self, c: &Command, clip: Rect, title: &[u8]) {
            unsafe { chrome(self.0, ptr::null_mut(), c, clip, title) };
        }
        fn draw_key(&self, c: &Command, key: &PaintKey, layout: u8, symbols: bool, abc: bool) {
            unsafe { paint::key(self.0, c, key, layout, symbols, abc) };
        }
        fn draw_text(&self, c: &Command, clip: Rect, text: &[u8]) {
            unsafe { self.0.draw_text(c, clip, abi::Text::from_terminated(text)) };
        }
    }
    #[no_mangle]
    unsafe extern "C" fn xp_keyboard_last_image(activity: *mut c_void) -> *mut c_void {
        let Some(super::super::Target::Keyboard(k)) = app().and_then(|a| a.navigation.current())
        else {
            return ptr::null_mut();
        };
        let keyboard = k.as_ref();
        if keyboard.host().object.as_ptr() != activity {
            return ptr::null_mut();
        }
        keyboard
            .last_image()
            .map_or(ptr::null_mut(), |b| Box::into_raw(b).cast())
    }
    #[no_mangle]
    unsafe extern "C" fn xp_keyboard_release_image(image: *mut c_void) {
        drop(Box::from_raw(image.cast::<KeyboardImage<NativeMemory>>()));
    }
    extern "C" {
        fn xp_native_keyboard_rows(
            out: *mut c_void,
            title: *const u8,
            scene: &SceneView,
            paint: &Paint,
        ) -> bool;
    }
    #[no_mangle]
    unsafe extern "C" fn xp_keyboard_image_rows(image: *const c_void, out: *mut c_void) -> bool {
        let Some(app) = app() else { return false };
        let image = &*image.cast::<KeyboardImage<NativeMemory>>();
        unsafe extern "C" fn valid(ctx: *mut c_void, id: u32, generation: u32) -> u8 {
            u8::from((*ctx.cast::<&mut dyn Resources>()).valid(id, generation))
        }
        unsafe extern "C" fn draw(
            ctx: *mut c_void,
            _: *const GlyphTarget,
            c: *const Command,
            r: Rect,
        ) {
            (*ctx.cast::<&mut dyn Resources>()).paint(&*c, r);
        }
        image
            .rebuild(
                &xp_keyboard_layouts(),
                &metrics(app.resources),
                &Painter(app.resources),
                |scene, title, mut bindings| {
                    let paint = Paint {
                        context: ptr::from_mut(&mut bindings).cast(),
                        clear: None,
                        text: None,
                        resource_valid: Some(valid),
                        resource: Some(draw),
                    };
                    let view = SceneView {
                        commands: scene.commands.as_ptr(),
                        text: scene.text.as_ptr(),
                        interactions: ptr::null(),
                        generation: 1,
                        command_count: scene.commands.len() as u16,
                        text_len: scene.text.len() as u16,
                        interaction_count: 0,
                        refresh: scene.refresh as u8,
                        reserved: 0,
                    };
                    xp_native_keyboard_rows(out, title.as_ptr(), &view, &paint)
                },
            )
            .unwrap_or(false)
    }
}

#[inline(never)]
pub(super) fn create(
    app: &'static App,
    descriptor: &Launch,
    from_opds: bool,
) -> Option<StableOwner<Keyboard>> {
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
    let object = NonNull::new(unsafe { xp_keyboard_launch() });
    // OPDS historically aborts if the native keyboard allocation fails.
    if from_opds && object.is_none() {
        #[cfg(not(feature = "app-test"))]
        unsafe {
            crate::abort()
        }
        #[cfg(feature = "app-test")]
        panic!("OPDS keyboard allocation failed");
    }
    Keyboard::try_shell(NativeHost {
        app,
        object: object?,
        pending: Cell::new(Some(pending)),
    })
    .map(StableOwner::from)
}
#[inline(never)]
pub(super) fn launch(descriptor: &Launch) -> bool {
    launch_from(descriptor, false)
}
pub(super) fn launch_from(descriptor: &Launch, from_opds: bool) -> bool {
    let Some(app) = app() else { return false };
    let Some(keyboard) = create(app, descriptor, from_opds) else {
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
