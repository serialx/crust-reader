//! The services that rows.rs uses: the renderer, the display and the list of the start screens.
//! The caller holds the render lock for each of them.
use super::{
    list::{self, Replay, Use},
    *,
};
pub(super) use crate::{
    app::epub::{
        render::actions::{allows_changed_source, replay as actions, Source},
        render_resources::ActionLabels as Labels,
    },
    display_source::{DisplayPlaneSource, DisplaySource},
};
use crate::{
    app::{epub::display::Query, resources::Buffer, text_paint},
    page_render::direct::xp_native_render_target,
    ui_plan::{self, Plan, Recorder},
};
use xp_core::glyph::Clip;
pub(super) use xp_core::glyph::GlyphTarget;
use xp_ui::{
    boot::view::{self, Layout},
    scene::{Command, Rect, Scene},
};

// The sleep module declares the same entry with its own names for these types.
#[allow(clashing_extern_declarations)]
extern "C" {
    fn freeink_x3_abandon_band();
    /// Store the owner and its root until the next screen.
    fn xp_native_sleep_publish(owner: Raw, replay: Replay);
}
fn app() -> &'static App {
    app::app().unwrap()
}
pub(super) fn geometry() -> BandGeometry {
    BandGeometry::current()
}
pub(super) unsafe fn target() -> GlyphTarget {
    let mut out = MaybeUninit::<Target>::uninit();
    // A page is not text, so the font scan state in the result has no meaning here.
    xp_native_render_target(out.as_mut_ptr());
    out.assume_init().glyphs
}
pub(super) unsafe fn inverted() -> bool {
    app().epub.query(Query::Inverted) != 0
}
pub(super) unsafe fn install(source: *mut DisplaySource) -> bool {
    app().epub.source(source)
}
pub(super) unsafe fn detach() {
    app().epub.source(ptr::null_mut());
}
pub(super) unsafe fn abandon() {
    freeink_x3_abandon_band()
}
pub(super) unsafe fn publish(owner: Raw, replay: Replay) {
    xp_native_sleep_publish(owner, replay)
}
pub(super) fn refused() {
    log::message(
        app().epub,
        0,
        b"XTR",
        format_args!("Band refusal: source-install"),
    );
}

pub(super) struct Strip(Buffer);
impl Strip {
    pub(super) fn new(bytes: usize) -> Option<Self> {
        Buffer::allocate(app().resources, app::abi::MEMORY_DEFAULT, bytes).map(Self)
    }
    pub(super) fn as_ptr(&self) -> *mut u8 {
        self.0.as_ptr()
    }
}

pub(super) unsafe fn label() -> wire::Text {
    app().resources.translate(STR_PAGE_LOAD_ERROR)
}
pub(super) unsafe fn error_layout(layout: &mut Layout) {
    let mut native = MaybeUninit::uninit();
    (XP_XTC_PHYSICAL.chapters)(native.as_mut_ptr(), ptr::null_mut());
    let native = native.assume_init();
    layout.screen = native.screen;
    layout.error_font = native.title_font;
    layout.line_height = app().resources.line_height(native.title_font) as i16;
}
pub(super) unsafe fn text_width(text: wire::Text, font: i32, style: u8) -> i32 {
    app().resources.text_width(text, font, style)
}

// The recorder borrows the label only until the list has its plan.
fn recorder(label: &wire::Text) -> Recorder {
    Recorder {
        context: ptr::from_ref(label).cast_mut().cast(),
        valid: Some(valid),
        resource: Some(record),
        preview: ptr::null_mut(),
    }
}
unsafe extern "C" fn valid(_: Raw, handle: u32, generation: u32) -> bool {
    handle == view::ERROR && generation == 1
}
unsafe extern "C" fn record(
    label: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let mut page = list::target();
    page.glyphs.clip = Clip {
        left: clip.x.into(),
        top: clip.y.into(),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    let bytes = (*label.cast::<wire::Text>()).bytes().unwrap_or_default();
    text_paint::draw(command, bytes, &page, true, plan.cast());
    ui_plan::xp_ui_plan_ready(&*plan)
}
pub(super) unsafe fn list_deliver(
    scene: &Scene<'_>,
    label: wire::Text,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    list::replay(app(), scene, &recorder(&label), visit, context, out)
}
pub(super) unsafe fn list_present(scene: &Scene<'_>, label: wire::Text) -> bool {
    list::show(app(), scene, &recorder(&label)).is_some()
}
