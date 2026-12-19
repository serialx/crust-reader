use super::{abi, app, App, Owner, StableOwner, Transition};
use core::{
    alloc::Layout as Allocation,
    cell::Cell,
    ffi::{c_void, CStr},
    ptr::NonNull,
};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    ffi::Paint,
    model::{Input, Metrics as TextMetrics},
    scene::{Command, Rect, Refresh, Scene},
    utility::{
        owner::{self, Host, Label, Log, Memory, Resources},
        Layout,
    },
};

#[cfg(test)]
pub(super) use super::abi::DialogInterval as Interval;
pub(super) use super::abi::DialogLaunch as Launch;
extern "C" {
    fn xp_dialog_launch(object: *mut c_void, out: *mut Launch);
    fn xp_dialog_release_launch(object: *mut c_void);
    fn xp_dialog_footer(object: *mut c_void, clip: Rect, labels: *const abi::Text);
    fn xp_dialog_log(object: *mut c_void, event: u8, bytes: u32);
    fn xp_dialog_deliver(legacy: *const abi::Legacy, parent: *mut c_void, kind: u8, value: u32);
}
pub(super) struct NativeMemory;
unsafe impl Memory for NativeMemory {
    #[cfg(test)]
    fn owner(layout: Allocation) -> *mut u8 {
        super::dialog_tests::allocate_shell(layout)
    }
    fn allocate(layout: Allocation) -> *mut u8 {
        assert!(layout.align() <= core::mem::align_of::<usize>());
        let pointer =
            unsafe { (app().expect("dialog App").resources.buffer_allocate)(0, layout.size()) };
        if !pointer.is_null() {
            unsafe { pointer.write_bytes(0, layout.size()) };
        }
        pointer
    }
    unsafe fn release(pointer: *mut u8, _: Allocation) {
        unsafe { (app().expect("dialog App").resources.buffer_release)(0, pointer) };
    }
}
pub(super) struct NativeHost {
    app: &'static App,
    object: *mut c_void,
    adopted: Cell<bool>,
    painted_selection: Cell<u8>,
    message_font: i32,
}
impl Drop for NativeHost {
    fn drop(&mut self) {
        if self.adopted.get() {
            unsafe { (self.app.legacy.destroy)(self.object) };
        }
    }
}
fn native_text(value: &CStr) -> abi::Text {
    abi::Text::from_terminated(value.to_bytes_with_nul())
}
unsafe extern "C" fn valid<R: Resources>(p: *mut c_void, h: u32, g: u32) -> u8 {
    unsafe { &mut *p.cast::<R>() }.valid(h, g).into()
}
unsafe extern "C" fn paint<R: Resources>(
    p: *mut c_void,
    _: *const GlyphTarget,
    c: *const Command,
    clip: Rect,
) {
    unsafe { &mut *p.cast::<R>() }.paint(unsafe { &*c }, clip);
}
fn dialog_paint<R: Resources>(resources: &mut R) -> Paint {
    Paint {
        context: (resources as *mut R).cast(),
        clear: None,
        text: None,
        resource_valid: Some(valid::<R>),
        resource: Some(paint::<R>),
    }
}
pub(super) struct Fonts<'a>(pub(super) &'a abi::Resources);
impl TextMetrics for Fonts<'_> {
    fn width(&mut self, font: i32, text: &[u8], style: u8) -> i32 {
        unsafe { self.0.text_width(abi::Text::from_bytes(text), font, style) }
    }
    fn line_height(&mut self, font: i32) -> i32 {
        unsafe { self.0.line_height(font) }
    }
}
unsafe impl Host for NativeHost {
    type Memory = NativeMemory;
    fn lock(&self) {
        unsafe { (self.app.runtime.model_lock)() };
    }
    fn unlock(&self) {
        unsafe { (self.app.runtime.model_unlock)() };
    }
    fn layout(&self) -> Layout {
        let mut layout = Layout::default();
        unsafe { self.app.resources.sample_utility(&mut layout) };
        layout
    }
    fn with_translation<R>(&self, id: u16, consume: impl FnOnce(&CStr) -> R) -> R {
        let text = unsafe { self.app.resources.translate(id) };
        consume(if text.len == 0 {
            c""
        } else {
            unsafe { CStr::from_ptr(text.data.cast()) }
        })
    }
    fn format_number(&self, id: u16, value: i32, unsigned: bool, out: &mut [u8]) {
        if unsigned {
            self.with_translation(id, |format| {
                owner::format_number(out, format.to_bytes(), value)
            });
        } else {
            owner::format_number(out, b"%d", value);
        }
    }
    fn with_metrics<R>(&self, consume: impl FnOnce(&mut dyn TextMetrics) -> R) -> R {
        consume(&mut Fonts(self.app.resources))
    }
    fn text_height(&self, text: &CStr, font: i32, width: i16, style: u8, lines: u8) -> i16 {
        unsafe {
            self.app
                .resources
                .wrapped_height(native_text(text), font, width, style, lines)
        }
    }
    type Painted<'a> = super::scene::Painted<'a>;
    #[inline(never)]
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        resources: &mut impl Resources,
    ) -> Option<Self::Painted<'a>> {
        unsafe {
            super::scene::present(
                self.app.resources,
                super::scene::SimpleScreen::Dialog,
                core::ptr::null(),
                scene,
                &dialog_paint(resources),
                scene.refresh,
            )
        }
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn paint_message<'a>(
        &self,
        scene: &'a Scene<'_>,
        resources: &mut impl Resources,
        storage: *mut [Command; 2],
    ) -> Option<Self::Painted<'a>> {
        unsafe {
            super::scene::present_with_owner(
                self.app.resources,
                super::scene::SimpleScreen::Message,
                core::ptr::null(),
                scene,
                &dialog_paint(resources),
                scene.refresh,
                storage.cast(),
            )
        }
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn forget_message(&self, storage: *mut [Command; 2]) {
        super::scene::forget_command_source((storage.cast(), 2));
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn begin_dialog(&self, layout: *mut Layout, retiring_selection: Option<u8>) -> *const c_void {
        extern "C" {
            fn xp_native_dialog_begin(
                layout: *mut Layout,
                object: *mut c_void,
                selection: u8,
            ) -> *const c_void;
        }
        unsafe {
            xp_native_dialog_begin(layout, self.object, retiring_selection.unwrap_or(u8::MAX))
        }
    }
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn paint_dialog<'a, S: owner::Spec>(
        &self,
        scene: &'a Scene<'_>,
        resources: &mut impl Resources,
        owner: &owner::Dialog<Self, S>,
        layout: *mut Layout,
        parent: *const c_void,
    ) -> Option<Self::Painted<'a>> {
        unsafe extern "C" fn label<S: owner::Spec>(
            raw: *const c_void,
            _: *const c_void,
            handle: u32,
        ) -> *const u8 {
            // Native translations, literals and frame strings stay live under the render lock.
            let owner = unsafe { &*raw.cast::<owner::Dialog<NativeHost, S>>() };
            unsafe { owner.with_frame_label(handle, |s| s.as_ptr().cast()) }
        }
        let mut args = super::scene::DialogOperands {
            layout,
            parent,
            owner: core::ptr::from_ref(owner).cast(),
            label: label::<S>,
        };
        let painted = unsafe {
            super::scene::present_with_owner(
                self.app.resources,
                super::scene::SimpleScreen::Dialog,
                core::ptr::null(),
                scene,
                &dialog_paint(resources),
                scene.refresh,
                core::ptr::from_mut(&mut args).cast(),
            )
        };
        if painted.is_some() {
            self.painted_selection
                .set(unsafe { owner.frame_selection() });
        }
        painted
    }
    fn text(&self, command: &Command, clip: Rect, text: &CStr) {
        unsafe {
            self.app
                .resources
                .draw_text(command, clip, native_text(text))
        };
    }
    fn footer(&self, _: &Command, clip: Rect, labels: [Label; 4]) {
        let labels = labels.map(|label| match label {
            Label::Translation(id) => unsafe { self.app.resources.translate(id) },
            Label::Literal(text) => native_text(text),
        });
        unsafe { xp_dialog_footer(self.object, clip, labels.as_ptr()) };
    }
    fn refresh(&self, refresh: Refresh) {
        unsafe { (self.app.resources.refresh)(refresh as u8) };
    }
    fn request_update(&self, immediate: bool) {
        self.app.request(immediate);
    }
    fn haptic(&self) {
        unsafe { (self.app.runtime.touch_feedback)(0) };
    }
    fn finish(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    fn log(&self, event: Log) {
        let (event, bytes) = match event {
            Log::Enter => (0, 0),
            Log::Exit => (1, 0),
            Log::Arena(bytes) => (2, bytes as u32),
            Log::Build => (3, 0),
            Log::Paint => (4, 0),
            Log::MessageBuild => (5, 0),
        };
        unsafe { xp_dialog_log(self.object, event, bytes) };
    }
}
type Confirmation = owner::Dialog<NativeHost, owner::Confirmation<NativeMemory>>;
type IntervalOwner = owner::Dialog<NativeHost, owner::Interval>;
type Message = owner::Message<NativeHost>;
pub(super) enum Owned {
    Confirmation(StableOwner<Confirmation>),
    Interval(StableOwner<IntervalOwner>),
    Message(StableOwner<Message>),
}
#[derive(Clone, Copy)]
pub(super) enum Target {
    Confirmation(NonNull<Confirmation>),
    Interval(NonNull<IntervalOwner>),
    Message(NonNull<Message>),
}
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Result {
    Cancelled,
    // Last row painted by the resident dialog, or MAX for an unpainted result.
    Confirmed(u8),
    Interval(u32),
    MessageDismissed,
}
impl Owned {
    pub(super) fn target(&self) -> Target {
        match self {
            Self::Confirmation(o) => Target::Confirmation(o.pointer()),
            Self::Interval(o) => Target::Interval(o.pointer()),
            Self::Message(o) => Target::Message(o.pointer()),
        }
    }
    pub(super) fn is_reader(&self) -> bool {
        matches!(self, Self::Interval(o) if o.is_reader())
    }
}
impl Target {
    // App owns the target and excludes destruction throughout each dispatch.
    fn host(&self) -> &NativeHost {
        unsafe {
            match self {
                Self::Confirmation(o) => o.as_ref().host(),
                Self::Interval(o) => o.as_ref().host(),
                Self::Message(o) => o.as_ref().host(),
            }
        }
    }
    pub(super) fn facts(&self) -> abi::LegacyFacts {
        let h = self.host();
        if h.object.is_null() {
            return abi::LegacyFacts {
                kind: u8::MAX,
                reader: 0,
                remote_input: 0,
                prevent_sleep: 0,
                exclusive_storage: 0,
                skip_delay: 0,
                input_over_page: 0,
            };
        }
        unsafe { (h.app.legacy.facts)(h.object, 0, 0) }
    }
    #[inline(never)]
    pub(super) fn enter(&self) {
        unsafe {
            match self {
                Self::Confirmation(o) => {
                    o.as_ref().enter();
                }
                Self::Interval(o) => {
                    o.as_ref().enter();
                }
                Self::Message(o) => {
                    o.as_ref().enter(o.as_ref().host().message_font);
                }
            }
        }
    }
    #[inline(never)]
    pub(super) fn input(&self, input: Input) {
        unsafe {
            match self {
                Self::Confirmation(o) => o.as_ref().input(input),
                Self::Interval(o) => o.as_ref().input(input),
                Self::Message(o) => o.as_ref().input(input),
            }
        }
    }
    #[inline(never)]
    pub(super) fn render(&self) -> bool {
        unsafe {
            match self {
                Self::Confirmation(o) => o.as_ref().render(),
                Self::Interval(o) => o.as_ref().render(),
                Self::Message(o) => {
                    o.as_ref().render();
                    true
                }
            }
        }
    }
    #[inline(never)]
    pub(super) fn exit(&self) {
        unsafe {
            match self {
                Self::Confirmation(o) => o.as_ref().exit(),
                Self::Interval(o) => o.as_ref().exit(),
                Self::Message(o) => o.as_ref().exit(),
            }
        }
    }
    #[inline(never)]
    pub(super) fn with_result(self, consume: impl FnOnce(super::ActivityResult)) {
        let result = unsafe {
            match self {
                Self::Confirmation(o) => o.as_ref().take_result().map(|r| match r {
                    owner::ConfirmationResult::Confirmed => {
                        Result::Confirmed(o.as_ref().host().painted_selection.get())
                    }
                    owner::ConfirmationResult::Cancelled => Result::Cancelled,
                }),
                Self::Interval(o) => o.as_ref().take_result().map(|r| match r {
                    owner::IntervalResult::Interval(v) => Result::Interval(v),
                    owner::IntervalResult::Cancelled => Result::Cancelled,
                }),
                Self::Message(o) => {
                    o.as_ref().dismiss();
                    o.as_ref().take_result().map(|_| Result::MessageDismissed)
                }
            }
        };
        // Extraction loans end before the continuation destroys the owner.
        consume(super::ActivityResult::Dialog(result));
    }
}
#[inline(never)]
pub(super) fn create(object: NonNull<c_void>) -> Option<Owned> {
    let app = app()?;
    let mut launch = core::mem::MaybeUninit::uninit();
    unsafe { xp_dialog_launch(object.as_ptr(), launch.as_mut_ptr()) };
    let launch = unsafe { launch.assume_init() };
    let host = NativeHost {
        app,
        object: object.as_ptr(),
        adopted: Cell::new(false),
        painted_selection: Cell::new(u8::MAX),
        message_font: launch.message_font,
    };
    let owner = match launch.kind {
        0 => Owned::Confirmation(StableOwner::from(Confirmation::confirmation(
            host,
            unsafe { launch.heading.bytes() }?,
            unsafe { launch.body.bytes() }?,
            unsafe { launch.cancel.bytes() }?,
            unsafe { launch.confirm.bytes() }?,
        )?)),
        1 => {
            let v = launch.interval;
            use xp_core::i18n::ids::STR_NONE_OPT;
            Owned::Interval(StableOwner::from(IntervalOwner::interval(
                host,
                owner::Interval {
                    title: v.title,
                    format: (v.format != STR_NONE_OPT).then_some(v.format),
                    boundary: (v.boundary != STR_NONE_OPT).then_some(v.boundary),
                    initial: v.initial,
                    minimum: v.minimum,
                    maximum: v.maximum,
                    small_step: v.small_step,
                    large_step: v.large_step,
                    edge_buttons: v.edge_buttons != 0,
                    reader: v.reader != 0,
                },
            )?))
        }
        2 => {
            let refresh = match launch.refresh {
                0 => Refresh::None,
                1 => Refresh::Fast,
                2 => Refresh::Half,
                3 => Refresh::Full,
                _ => return None,
            };
            Owned::Message(StableOwner::from(Message::try_new(
                host,
                unsafe { launch.body.bytes() }?,
                launch.style,
                refresh,
            )?))
        }
        _ => return None,
    };
    owner.target().host().adopted.set(true);
    unsafe { xp_dialog_release_launch(object.as_ptr()) };
    Some(owner)
}
#[inline(never)]
pub(super) fn create_launch(app: &App, launch: &abi::Launch) -> Option<Owner> {
    if launch.kind == abi::MESSAGE {
        // Navigation lends the descriptor and text until this call returns.
        let message = unsafe { launch.value.message.as_ref() }?;
        let host = NativeHost {
            app: super::app()?,
            object: core::ptr::null_mut(),
            adopted: Cell::new(false),
            painted_selection: Cell::new(u8::MAX),
            message_font: message.font,
        };
        return Some(Owner::Dialog(Owned::Message(StableOwner::from(
            Message::try_new(
                host,
                unsafe { message.text.bytes() }?,
                message.style,
                Refresh::Fast,
            )?,
        ))));
    }
    let object = NonNull::new(unsafe { (app.legacy.create)(launch) })?;
    match create(object) {
        Some(owner) => Some(Owner::Dialog(owner)),
        None => {
            unsafe { (app.legacy.destroy)(object.as_ptr()) };
            None
        }
    }
}
#[inline(never)]
pub(super) fn deliver(app: &App, parent: super::Target, result: Option<Result>) {
    if let super::Target::Legacy(parent) | super::Target::SettingsSection(parent) = parent {
        let (kind, value) = match result {
            Some(Result::Cancelled) => (0, 0),
            Some(Result::Interval(v)) => (2, v),
            Some(Result::MessageDismissed) => (3, 0),
            _ => (1, 0),
        };
        unsafe { xp_dialog_deliver(app.legacy, parent.as_ptr(), kind, value) };
    }
}
/// # Safety
/// Loop-only, unadopted native dialog wrapper. Acceptance transfers it once;
/// rejection leaves ownership with the caller.
#[no_mangle]
pub unsafe extern "C" fn xp_app_dialog_push(object: *mut c_void) -> u8 {
    let (Some(app), Some(object)) = (app(), NonNull::new(object)) else {
        return 0;
    };
    let Some(owner) = create(object) else {
        return 0;
    };
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Push(Owner::Dialog(owner)));
    1
}

/// # Safety
/// Host pixel tests lend two aligned writable commands.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_message_commands(
    screen: Rect,
    font: i32,
    style: u8,
    text_len: u16,
    width: i32,
    height: i32,
    out: *mut Command,
) -> u8 {
    let Some(out) = (unsafe { out.cast::<[Command; 2]>().as_mut() }) else {
        return 0;
    };
    let Ok(commands) =
        xp_ui::model::message_commands(screen, font, style, usize::from(text_len), width, height)
    else {
        return 0;
    };
    *out = commands;
    1
}

// The replayed confirmation can outlive the dialog. Only its labels and selection survive.
#[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
pub(super) mod replay {
    use super::{abi, app, native_text, Fonts};
    use core::ffi::{c_char, CStr};
    use xp_ui::{
        ffi::{Buffer, SceneView},
        scene::Error,
        utility::{build_scene, view, Facts, Feedback, Screen, State, Texts},
    };

    struct Labels<'a> {
        fonts: &'a abi::Resources,
        values: &'a [*const c_char; 4],
    }

    impl Labels<'_> {
        fn text(&self, handle: u32) -> Result<&CStr, Error> {
            let p = *self
                .values
                .get(handle.wrapping_sub(1) as usize)
                .ok_or(Error::Invalid)?;
            if p.is_null() {
                return Err(Error::Invalid);
            }
            Ok(unsafe { CStr::from_ptr(p) })
        }
    }
    impl Texts for Labels<'_> {
        fn present(&self, h: u32) -> Result<bool, Error> {
            Ok(!self.text(h)?.is_empty())
        }
        fn height(
            &self,
            h: u32,
            font: i32,
            width: i16,
            style: u8,
            lines: u8,
        ) -> Result<i16, Error> {
            let value = native_text(self.text(h)?);
            let height = unsafe { self.fonts.wrapped_height(value, font, width, style, lines) };
            (0..=4096)
                .contains(&height)
                .then_some(height)
                .ok_or(Error::Invalid)
        }
    }

    /// # Safety
    /// Four terminated labels and facts live through the call. The disjoint
    /// output scene and its command and hit arrays are exclusively writable.
    #[no_mangle]
    pub unsafe extern "C" fn xp_app_confirmation_view(
        selected: u8,
        facts: *const Facts,
        labels: *const [*const c_char; 4],
        buffer: *const Buffer,
        out: *mut SceneView,
    ) -> u8 {
        let (Some(app), Some(facts), Some(values), Some(buffer), Some(out)) = (
            app(),
            unsafe { facts.as_ref() },
            unsafe { labels.as_ref() },
            unsafe { buffer.as_ref() },
            unsafe { out.as_mut() },
        ) else {
            return 0;
        };
        let state = State {
            kind: Screen::Confirmation as u8,
            selected,
            ..State::default()
        };
        unsafe {
            build_scene(
                &state,
                facts,
                &mut Fonts(app.resources),
                &Labels {
                    fonts: app.resources,
                    values,
                },
                buffer,
                &mut Feedback::default(),
                out,
                view,
            )
        }
    }
}
