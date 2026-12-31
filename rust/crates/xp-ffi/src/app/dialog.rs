use super::{abi, app, resources::Label as TextLabel, App, Owner, StableOwner, Transition};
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
    #[cfg(any(
        not(crust_shipping),
        not(feature = "band-only"),
        feature = "simple-band-compare"
    ))]
    fn xp_dialog_footer(clip: Rect, labels: *const abi::Text);
    pub(super) fn xp_dialog_log(name: *const u8, event: u8, bytes: u32);
    #[cfg(any(feature = "app-test", test))]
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
enum Kind {
    Confirmation { delete: bool },
    Interval(super::resources::Text),
    Message { font: i32 },
}

pub(super) struct NativeHost {
    app: &'static App,
    kind: Kind,
    painted_selection: Cell<u8>,
}

#[cfg(test)]
impl Drop for NativeHost {
    fn drop(&mut self) {
        super::dialog_tests::host_dropped();
    }
}

fn native_text(value: &CStr) -> abi::Text {
    TextLabel::from_cstr(value).wire()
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
        let text = self.app.resources.translation(id).text();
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
    type Painted<'a> = super::scene::shown_list::Painted<'a>;
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    #[inline(never)]
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        resources: &mut impl Resources,
    ) -> Option<Self::Painted<'a>> {
        // The recorder refused. Without a refresh this takes the complete frame buffer.
        unsafe {
            super::scene::present(
                self.app.resources,
                super::scene::SimpleScreen::Dialog,
                core::ptr::null(),
                scene,
                &dialog_paint(resources),
                Refresh::None,
            )
        }
        .map(|painted| super::scene::shown_list::Painted::Buffered { _painted: painted })
    }
    #[cfg(not(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    )))]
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
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    fn paint_message<'a>(
        &self,
        scene: &'a Scene<'_>,
        resources: &mut impl Resources,
        storage: *mut [Command; 2],
    ) -> Option<Self::Painted<'a>> {
        let recorded = if scene.refresh == Refresh::None {
            None
        } else {
            unsafe { super::startup::replay::message(self.app, scene, storage) }
        };
        recorded.or_else(|| self.paint(scene, resources))
    }
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    fn forget_message(&self, storage: *mut [Command; 2]) {
        super::scene::shown_list::withdraw(storage);
    }
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    fn begin_dialog(&self, layout: *mut Layout, retiring_selection: Option<u8>) -> *const c_void {
        let delete = matches!(self.kind, Kind::Confirmation { delete: true });
        unsafe {
            super::startup::replay::dialog::begin::<super::startup::replay::dialog::Device>(
                layout.cast(),
                retiring_selection.filter(|_| delete),
            )
        }
    }
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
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
        use super::startup::replay::dialog;
        let kind = match self.kind {
            Kind::Interval(_) => dialog::Owner::Interval,
            _ => dialog::Owner::Confirmation,
        };
        let facts = dialog::Operands {
            kind,
            owner: core::ptr::from_ref(owner).cast_mut().cast(),
            // Only a floating interval uses the suspended settings list.
            parent: unsafe { super::settings::painted::recorded::parent(parent) }.cast_mut(),
        };
        let painted = unsafe { dialog::show(layout.cast(), scene, facts) }
            .map(|loan| super::scene::shown_list::Painted::Recorded { _loan: loan })
            .or_else(|| self.paint(scene, resources));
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
            Label::Translation(id) => self.app.resources.translation(id).text(),
            Label::Literal(text) => native_text(text),
        });
        #[cfg(not(any(
            not(crust_shipping),
            not(feature = "band-only"),
            feature = "simple-band-compare"
        )))]
        // SAFETY: the render token pins the translated labels and the current target.
        unsafe {
            super::hints::paint(self.app.resources, &labels, Some(clip))
        };
        #[cfg(any(
            not(crust_shipping),
            not(feature = "band-only"),
            feature = "simple-band-compare"
        ))]
        unsafe {
            xp_dialog_footer(clip, labels.as_ptr())
        };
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
        let name = match &self.kind {
            Kind::Confirmation { .. } => c"Confirmation".as_ptr().cast(),
            Kind::Interval(name) => name.wire().data,
            Kind::Message { .. } => c"FullScreenMessage".as_ptr().cast(),
        };
        unsafe { xp_dialog_log(name, event, bytes) };
    }
}
type Confirmation = owner::Dialog<NativeHost, owner::Confirmation<NativeMemory>>;
type IntervalOwner = owner::Dialog<NativeHost, owner::Interval>;
type Message = owner::Message<NativeHost>;

/// # Safety
/// The render lock pins the painted owner. `interval` names its type.
#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
pub(super) unsafe fn label(interval: bool, owner: *const c_void, handle: u32) -> *const u8 {
    if interval {
        (*owner.cast::<IntervalOwner>()).with_frame_label(handle, |s| s.as_ptr().cast())
    } else {
        (*owner.cast::<Confirmation>()).with_frame_label(handle, |s| s.as_ptr().cast())
    }
}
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
enum Borrowed<'a> {
    Confirmation(&'a Confirmation),
    Interval(&'a IntervalOwner),
    Message(&'a Message),
}
impl Target {
    fn borrow(&self) -> Borrowed<'_> {
        // SAFETY: App pins the owner for this dispatch. The borrow ends
        // before a result continuation can destroy or replace the target.
        unsafe {
            match self {
                Self::Confirmation(o) => Borrowed::Confirmation(o.as_ref()),
                Self::Interval(o) => Borrowed::Interval(o.as_ref()),
                Self::Message(o) => Borrowed::Message(o.as_ref()),
            }
        }
    }

    pub(super) fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: u8::MAX,
            reader: u8::from(matches!(self.borrow(), Borrowed::Interval(o) if o.is_reader())),
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    #[inline(never)]
    pub(super) fn enter(&self) {
        match self.borrow() {
            Borrowed::Confirmation(o) => {
                o.enter();
            }
            Borrowed::Interval(o) => {
                o.enter();
            }
            Borrowed::Message(o) => {
                if let Kind::Message { font } = o.host().kind {
                    o.enter(font);
                }
            }
        }
    }
    #[inline(never)]
    pub(super) fn input(&self, input: Input) {
        match self.borrow() {
            Borrowed::Confirmation(o) => o.input(input),
            Borrowed::Interval(o) => o.input(input),
            Borrowed::Message(o) => o.input(input),
        }
    }
    #[inline(never)]
    pub(super) fn render(&self) -> bool {
        match self.borrow() {
            Borrowed::Confirmation(o) => o.render(),
            Borrowed::Interval(o) => o.render(),
            Borrowed::Message(o) => {
                o.render();
                true
            }
        }
    }
    #[inline(never)]
    pub(super) fn exit(&self) {
        match self.borrow() {
            Borrowed::Confirmation(o) => o.exit(),
            Borrowed::Interval(o) => o.exit(),
            Borrowed::Message(o) => o.exit(),
        }
    }
    #[inline(never)]
    pub(super) fn with_result(self, consume: impl FnOnce(super::ActivityResult)) {
        let result = match self.borrow() {
            Borrowed::Confirmation(o) => o.take_result().map(|r| match r {
                owner::ConfirmationResult::Confirmed => {
                    Result::Confirmed(o.host().painted_selection.get())
                }
                owner::ConfirmationResult::Cancelled => Result::Cancelled,
            }),
            Borrowed::Interval(o) => o.take_result().map(|r| match r {
                owner::IntervalResult::Interval(v) => Result::Interval(v),
                owner::IntervalResult::Cancelled => Result::Cancelled,
            }),
            Borrowed::Message(o) => {
                o.dismiss();
                o.take_result().map(|_| Result::MessageDismissed)
            }
        };
        // Extraction loans end before the continuation destroys the owner.
        consume(super::ActivityResult::Dialog(result));
    }
}
#[inline(never)]
fn create(launch: &Launch) -> core::result::Result<Owned, Push> {
    let app = app().ok_or(Push::Unavailable)?;
    let host = |kind| NativeHost {
        app,
        kind,
        painted_selection: Cell::new(u8::MAX),
    };
    // Each span is borrowed only while the caller holds the launch descriptor.
    let bytes = |text: abi::Text| unsafe { text.bytes() }.ok_or(Push::Unavailable);
    Ok(match launch.kind {
        0 => {
            let labels = owner::Confirmation::copy(
                bytes(launch.heading)?,
                bytes(launch.body)?,
                bytes(launch.cancel)?,
                bytes(launch.confirm)?,
            )
            .ok_or(Push::Unavailable)?;
            let host = host(Kind::Confirmation {
                delete: launch.style == 1,
            });
            Owned::Confirmation(StableOwner::from(
                Confirmation::from_confirmation(host, labels).ok_or(Push::Rejected)?,
            ))
        }
        1 => {
            let name =
                super::resources::Text::copy(bytes(launch.name)?).map_err(|_| Push::Unavailable)?;
            let host = host(Kind::Interval(name));
            let v = launch.interval;
            use xp_core::i18n::ids::STR_NONE_OPT;
            Owned::Interval(StableOwner::from(
                IntervalOwner::interval(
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
                )
                .ok_or(Push::Rejected)?,
            ))
        }
        2 => {
            let refresh = match launch.refresh {
                0 => Refresh::None,
                1 => Refresh::Fast,
                2 => Refresh::Half,
                3 => Refresh::Full,
                _ => return Err(Push::Unavailable),
            };
            Owned::Message(StableOwner::from(
                Message::try_new(
                    host(Kind::Message {
                        font: launch.message_font,
                    }),
                    bytes(launch.body)?,
                    launch.style,
                    refresh,
                )
                .ok_or(Push::Rejected)?,
            ))
        }
        _ => return Err(Push::Unavailable),
    })
}

#[inline(never)]
pub(super) fn create_launch(launch: &abi::Launch) -> Option<Owner> {
    // Navigation lends the active union member through this call.
    let dialog = if launch.kind == abi::MESSAGE {
        let m = unsafe { launch.value.message.as_ref() }?;
        create(&Launch {
            kind: 2,
            message_font: m.font,
            body: m.text,
            style: m.style,
            refresh: Refresh::Fast as u8,
            ..unsafe { core::mem::zeroed() }
        })
    } else {
        create(unsafe { launch.value.dialog.as_ref() }?)
    };
    dialog.ok().map(Owner::Dialog)
}
#[cfg(any(feature = "app-test", test))]
#[inline(never)]
pub(super) fn deliver(app: &App, parent: super::Target, result: Option<Result>) {
    if let super::Target::Legacy(parent) = parent {
        let (kind, value) = match result {
            Some(Result::Cancelled) => (0, 0),
            Some(Result::Interval(v)) => (2, v),
            Some(Result::MessageDismissed) => (3, 0),
            _ => (1, 0),
        };
        unsafe { xp_dialog_deliver(app.legacy, parent.as_ptr(), kind, value) };
    }
}
// A missing launch leaves the parent untouched. Refused adoption runs its cancellation path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Push {
    Rejected,
    Pending,
    Unavailable,
}

pub(super) fn translated_title(app: &App, id: u16) -> abi::Text {
    // SAFETY: the application translation table lends static terminated text.
    unsafe { app.resources.translate_terminated(id) }.text()
}

/// Called on the input loop. The factory copies both spans before returning.
#[inline(always)]
pub(super) fn confirm(app: &App, title: u16, subject: &[u8]) -> Push {
    let descriptor = Launch {
        heading: translated_title(app, title),
        body: abi::Text::from_bytes(subject),
        // SAFETY: zero selects confirmation with default labels and no interval.
        ..unsafe { core::mem::zeroed() }
    };
    // SAFETY: the descriptor, translation and subject remain live for the call.
    unsafe { xp_app_dialog_push(&descriptor) }
}

/// # Safety
/// Loop only. The descriptor and all of its spans must remain readable until return.
#[no_mangle]
pub unsafe extern "C" fn xp_app_dialog_push(launch: *const Launch) -> Push {
    let (Some(app), Some(launch)) = (app(), unsafe { launch.as_ref() }) else {
        return Push::Unavailable;
    };
    let owner = match create(launch) {
        Ok(owner) => owner,
        Err(reason) => return reason,
    };
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Push(Owner::Dialog(owner)));
    Push::Pending
}

/// Host pixel tests lend two initialized commands.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub extern "C" fn xp_app_test_message_commands(
    screen: Rect,
    font: i32,
    style: u8,
    text_len: u16,
    width: i32,
    height: i32,
    out: Option<&mut [Command; 2]>,
) -> u8 {
    let Some(out) = out else {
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
#[cfg(any(test, all(feature = "display-uc8253", crust_shipping)))]
pub(super) mod replay {
    use super::{abi, app, native_text, Fonts};
    use core::ffi::{c_char, CStr};
    #[cfg(test)]
    use xp_ui::{
        ffi::{Buffer, SceneView},
        utility::{build_scene, view, Facts, Feedback, Screen, State},
    };
    use xp_ui::{scene::Error, utility::Texts};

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

    /// Build the scene of a confirmation from its four labels again and lend it to `consume`.
    #[cfg(all(
        crust_shipping,
        not(any(feature = "app-test", feature = "simple-band-compare"))
    ))]
    pub(in crate::app) unsafe fn question<R>(
        app: &super::App,
        selected: u8,
        labels: &[*const u8; 4],
        consume: impl FnOnce(&xp_ui::scene::Scene<'_>) -> R,
    ) -> Option<R> {
        use xp_ui::utility::Layout;
        struct Storage {
            layout: Layout,
            arena: frame::Storage,
        }
        let mut storage = crate::app::stable_owner::allocate(|out: *mut Storage| {
            // Every field is plain data and valid when it is zero.
            out.write_bytes(0, 1);
            (*out).layout = Layout::default();
        })?;
        let Storage { layout, arena } = &mut *storage;
        app.resources.sample_utility(layout);
        let texts = Labels {
            fonts: app.resources,
            values: &labels.map(|label| label.cast()),
        };
        Some(consume(&arena.scene(layout, &texts, selected)?))
    }

    pub(in crate::app) mod frame;

    /// # Safety
    /// Four terminated labels and facts live through the call. The disjoint
    /// output scene and its command and hit arrays are exclusively writable.
    #[cfg(test)]
    pub unsafe fn xp_app_confirmation_view(
        selected: u8,
        facts: &Facts,
        values: &[*const c_char; 4],
        buffer: &Buffer,
        out: &mut SceneView,
    ) -> u8 {
        let Some(app) = app() else { return 0 };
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
