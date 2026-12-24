//! The direct UC8253 toolbar: its device services, its replay and its detached rows.
//!
//! The render lock covers every call here except the detached tables. The detached rows own
//! a page and one overlay plan, so they can outlive the toolbar and the reader.
use super::super::{
    band_geometry::BandGeometry,
    book_owner::log,
    option_popup::dialog,
    render::{actions::DetachedRows, pages, xp_epub_page_actions},
    render_resources::{renderer::FrozenPage, ActionLabels},
    EpubSession,
};
use crate::{
    app::{
        self, abi, popup,
        scene::list::{xp_native_splash_adopt, Operations, Rows, Use},
        stable_owner::allocate,
    },
    font_registry::Owner,
    font_runtime::screen::{self, ScreenPixels},
    page_render::direct::{xp_native_render_target, Target},
    ui_plan::{
        files, xp_ui_plan_bytes, xp_ui_plan_create, xp_ui_plan_ready, xp_ui_plan_replay,
        xp_ui_plan_scene, Plan, Recorder,
    },
};
use alloc::boxed::Box;
use core::{
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};
use xp_core::{crc32, glyph::GlyphTarget};
use xp_ui::{ffi::SceneView, scene};

extern crate alloc;

pub(super) mod handles {
    pub use xp_ui::reader_chrome::{
        list::{HEADER, PROGRESS, TITLE},
        toolbar::{CONTENTS, NEXT, PAGE},
    };
}
#[path = "recipe.rs"]
pub(super) mod recipe;
use recipe::{Actions, Admission, Leaf, Pixels, Ports, Receipt, Resources};

type Raw = *mut c_void;
pub(super) type Replay = app::scene::list::Replay;

/// The recipe also runs on the host, where a stored pointer is a 4-byte handle.
#[repr(transparent)]
pub(super) struct Ptr<T>(*mut T);
impl<T> Clone for Ptr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Ptr<T> {}
impl<T> PartialEq for Ptr<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T> Ptr<T> {
    pub(super) fn new(p: *const T) -> Self {
        Self(p.cast_mut())
    }
    pub(super) fn null() -> Self {
        Self(ptr::null_mut())
    }
    pub(super) fn get(self) -> *mut T {
        self.0
    }
    pub(super) fn is_null(self) -> bool {
        self.0.is_null()
    }
}

const BUDGET: usize = 24 * 1024;

/// The page and the toolbar above it. The panel feed reads both.
#[repr(C)]
pub(super) struct Layers {
    pub(super) page: *mut FrozenPage,
    pub(super) overlay: Option<Box<Plan>>,
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Layers>() == 8 && size_of::<Detached>() == 68);
    assert!(size_of::<Actions>() == size_of::<ActionLabels>());
};

/// Lends the font files for measurement until it drops.
pub(super) struct Metrics(*const Owner);
impl Drop for Metrics {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { files::xp_font_files_cancel(self.0) };
        }
    }
}

/// The physical services of the recipe on the device.
pub(super) struct Device<L> {
    fonts: *const Owner,
    layers: fn() -> Option<L>,
    visit: Use,
    context: Raw,
}
impl<L> Device<L> {
    pub(super) unsafe fn new(layers: fn() -> Option<L>) -> Self {
        Self {
            fonts: fonts(),
            layers,
            visit: None,
            context: ptr::null_mut(),
        }
    }
}

unsafe fn fonts() -> *const Owner {
    app::app().unwrap().resources.font_owner.get().cast()
}
#[inline(never)]
pub(super) unsafe fn target() -> Target {
    let mut page = MaybeUninit::uninit();
    xp_native_render_target(page.as_mut_ptr());
    page.assume_init()
}
/// A toolbar needs a whole mono panel target, not a strip or a font scan.
pub(super) unsafe fn panel(t: &GlyphTarget) -> bool {
    let g = BandGeometry::current();
    t.width == g.width as i32
        && t.height == g.height as i32
        && t.stride == g.stride as i32
        && t.strip == 0
        && t.scanning == 0
        && t.plane == 0
}
#[inline(never)]
pub(super) unsafe fn orientation() -> u8 {
    target().glyphs.orientation
}

/// Records one scene through the services that paint the live toolbar.
struct Recording<'a, R> {
    resources: &'a R,
    services: &'static abi::Resources,
}
impl<R: Resources> Recording<'_, R> {
    unsafe extern "C" fn valid(raw: Raw, handle: u32, generation: u32) -> bool {
        (*raw.cast::<Self>()).resources.valid(handle, generation)
    }
    unsafe extern "C" fn paint(
        raw: Raw,
        _: *mut Plan,
        command: &scene::Command,
        clip: scene::Rect,
        _: *const u8,
        _: usize,
    ) -> bool {
        let this = &*raw.cast::<Self>();
        match this.resources.resolve(command) {
            Some(Leaf::Icon) => app::icons::draw(command.resource, command.rect, clip, 0),
            Some(Leaf::Text(text)) => this.services.draw_text(
                command,
                clip,
                abi::Text::from_terminated(text.to_bytes_with_nul()),
            ),
            None => return false,
        }
        true
    }
}

extern "C" {
    fn xp_native_dictionary_record_begin(storage: *mut usize, plan: Raw);
    fn xp_native_dictionary_record_end(storage: *mut usize);
}

impl<L: AsMut<Option<Box<Plan>>>> Ports for Device<L> {
    type Plan = Box<Plan>;
    type Metrics = Metrics;
    type Commands = Box<[scene::Command]>;
    type Layers = L;

    fn action_font(&self) -> i32 {
        dialog::ui_font()
    }
    fn dialog_font(&self) -> i32 {
        dialog::ui_font()
    }
    fn metrics(&mut self) -> Metrics {
        unsafe {
            if !files::xp_font_files_begin(self.fonts) {
                return Metrics(ptr::null());
            }
            let font = self.action_font();
            screen::xp_font_screen_page_pixels(self.fonts, font, c" ".as_ptr().cast(), 1);
        }
        Metrics(self.fonts)
    }
    fn plan(&mut self, budget: usize) -> Option<Box<Plan>> {
        let g = BandGeometry::current();
        unsafe {
            let raw = xp_ui_plan_create(g.width as u16, g.height as u16, budget);
            NonNull::new(raw).map(|p| Box::from_raw(p.as_ptr()))
        }
    }
    fn plan_ready(&mut self, plan: &Box<Plan>) -> bool {
        xp_ui_plan_ready(plan)
    }
    fn scan(&mut self) -> bool {
        unsafe { screen::xp_font_screen_scan_pixels(self.fonts) }
    }
    fn pin(&mut self) -> bool {
        unsafe { screen::xp_font_screen_pin_resident(self.fonts) }
    }
    fn end(&mut self) -> bool {
        unsafe { screen::xp_font_screen_end(self.fonts) }
    }
    fn generation(&mut self) -> u32 {
        unsafe { (*(*self.fonts).registry.generation).load(Ordering::Acquire) }
    }
    fn load(&mut self, plan: Option<&mut Box<Plan>>) -> Pixels {
        const PIXELS_ONLY: u8 = 0;
        let plan = plan.map_or(ptr::null_mut(), |p| ptr::from_mut(&mut **p));
        match unsafe { screen::xp_font_screen_load_pixels(self.fonts, PIXELS_ONLY, plan.cast()) } {
            ScreenPixels::Failed => Pixels::Failed,
            ScreenPixels::Resident => Pixels::Resident,
            ScreenPixels::Reloaded => Pixels::Reloaded,
            ScreenPixels::Bound => Pixels::Bound,
            ScreenPixels::Degraded => Pixels::Degraded,
        }
    }
    fn degraded(&mut self) {
        log::message(
            app::app().unwrap().epub,
            1,
            b"FBF",
            format_args!("Toolbar used built-in glyphs for unavailable SD characters"),
        );
    }
    #[inline(never)]
    fn actions(&mut self, plan: &mut Box<Plan>, actions: &Actions) {
        unsafe {
            let mut facts = popup::Facts::default();
            (app::app().unwrap().resources.popup_facts)(&mut facts);
            for (message, percent) in actions.layers() {
                let text = CStr::from_ptr(message.cast()).to_bytes();
                let bounds = popup::label_bounds(&facts, text);
                popup::record_label(&facts, bounds, text, percent, plan);
            }
        }
    }
    #[inline(never)]
    fn scene<R: Resources>(
        &mut self,
        plan: &mut Box<Plan>,
        commands: &[scene::Command],
        resources: &R,
    ) -> bool {
        unsafe {
            let view = SceneView {
                commands: commands.as_ptr(),
                generation: 1,
                command_count: commands.len() as u16,
                ..core::mem::zeroed()
            };
            let mut context = Recording {
                resources,
                services: app::app().unwrap().resources,
            };
            let recorder = Recorder {
                context: ptr::from_mut(&mut context).cast(),
                valid: Some(Recording::<R>::valid),
                resource: Some(Recording::<R>::paint),
                preview: ptr::null_mut(),
            };
            let (clip, orientation) = {
                let target = target().glyphs;
                (target.clip, target.orientation)
            };
            let plan = ptr::from_mut(&mut **plan);
            let mut scope = MaybeUninit::<[usize; 4]>::uninit();
            xp_native_dictionary_record_begin(scope.as_mut_ptr().cast(), plan.cast());
            let ready = xp_ui_plan_scene(plan, &view, orientation, clip, &recorder, None);
            xp_native_dictionary_record_end(scope.as_mut_ptr().cast());
            ready
        }
    }
    fn dialog(&mut self, plan: &mut Box<Plan>, popup: Ptr<c_void>, selection: i32) {
        let mut request = super::Dialog {
            plan: &mut **plan,
            popup: popup.get(),
            selection,
        };
        unsafe { super::prepare(super::Prepare::Dialog, &mut request) };
    }
    fn selection(&mut self, popup: Ptr<c_void>) -> i32 {
        unsafe { dialog::selection(popup.get()) }
    }

    fn layers(&mut self) -> Option<L> {
        (self.layers)()
    }
    fn commands(&mut self, count: usize) -> Option<Box<[scene::Command]>> {
        // Every entry is written before it is read.
        let layout = core::alloc::Layout::array::<scene::Command>(count).ok()?;
        if layout.size() == 0 {
            return None;
        }
        unsafe {
            let raw = NonNull::new(alloc::alloc::alloc_zeroed(layout))?;
            let entries = ptr::slice_from_raw_parts_mut(raw.as_ptr().cast(), count);
            Some(Box::from_raw(entries))
        }
    }

    fn orientation(&mut self) -> u8 {
        unsafe { orientation() }
    }
    fn font_identity(
        &mut self,
        reader: Ptr<c_void>,
        commands: &[scene::Command],
        extra: &[i32],
    ) -> Option<u32> {
        unsafe { super::font_identity(&*reader.get().cast::<EpubSession>(), commands, extra) }
    }
    fn popup(&mut self, reader: Ptr<c_void>) -> Ptr<c_void> {
        Ptr::new(unsafe { super::open_dialog(&*reader.get().cast::<EpubSession>()) })
    }
    fn borrow_pending(&mut self, source: &recipe::Source) -> bool {
        unsafe { super::pending::borrow(ptr::from_ref(source).cast(), self.visit, self.context) }
    }
    #[inline(never)]
    fn title(
        &mut self,
        reader: Ptr<c_void>,
        visit: impl FnOnce(&mut Self, Option<&CStr>) -> bool,
    ) -> bool {
        let owner = unsafe { &*reader.get().cast::<EpubSession>() };
        let access = unsafe { owner.borrowed_resources() };
        owner
            .current_chapter_title(&access, |text| {
                let title =
                    (!text.data.is_null()).then(|| unsafe { CStr::from_ptr(text.data.cast()) });
                visit(self, title)
            })
            .unwrap_or(false)
    }
}

impl From<&ActionLabels> for Actions {
    fn from(labels: &ActionLabels) -> Self {
        Self {
            messages: labels.messages,
            progress: labels.progress,
        }
    }
}

/// One rebuilt page with the toolbar recorded above it.
struct Detached {
    overlay: Option<Box<Plan>>,
    page: DetachedRows,
    target: GlyphTarget,
}
impl Detached {
    unsafe fn plan_bytes(&self) -> usize {
        self.overlay.as_ref().map_or(0, |p| xp_ui_plan_bytes(p))
    }

    /// The page is complete and has its strip before the toolbar is recorded.
    #[inline(never)]
    unsafe fn open(&mut self, reader: &EpubSession, repeat: bool) -> Option<(ActionLabels, u32)> {
        let page = target();
        if !panel(&page.glyphs) {
            return None;
        }
        self.target = page.glyphs;
        let mut labels = ActionLabels::default();
        let rows = xp_epub_page_actions(reader, Some(&mut labels))?;
        let owner = ptr::from_ref(reader).cast_mut().cast();
        let out = ptr::from_mut(&mut self.page).cast();
        if !rows(owner, None, ptr::null_mut(), out, repeat) {
            return None;
        }
        // The white page of a lost section has no frozen page.
        let images = pages::shown(reader)?.toolbar_image_state();
        self.page.prepare().then_some((labels, images))
    }

    #[inline(never)]
    unsafe fn capture(receipt: &Receipt, repeat: bool) -> Option<Box<Self>> {
        let mut item = allocate(|p: *mut Self| {
            p.write(Self {
                overlay: None,
                page: DetachedRows::EMPTY,
                target: core::mem::zeroed(),
            })
        })?;
        let (labels, images) = item.open(&*receipt.reader().cast(), repeat)?;
        let available = BUDGET - size_of::<Self>() - 8;
        receipt
            .record(
                &mut Device::<Unstaged>::new(|| None),
                &mut item.overlay,
                Some(&Actions::from(&labels)),
                available,
                images,
            )
            .then_some(item)
    }
}

/// A replay records into its detached rows. It has no live layers.
struct Unstaged;
impl AsMut<Option<Box<Plan>>> for Unstaged {
    fn as_mut(&mut self) -> &mut Option<Box<Plan>> {
        unreachable!()
    }
}

static ONCE: Operations = Operations {
    band: xp_toolbar_band,
    release: xp_toolbar_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: Some(xp_toolbar_plan_bytes),
    all_prepared: true,
};
static REPEATED: Operations = Operations {
    prepare: Some(xp_toolbar_prepare),
    release_pixels: Some(xp_toolbar_release_pixels),
    ..ONCE
};

/// Lend or detach the toolbar on the panel. The receipt lives in the toolbar's command arena
/// until the toolbar draws again or closes.
#[no_mangle]
pub(super) unsafe extern "C" fn xp_toolbar_replay(
    raw: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let receipt = &*raw.cast::<Receipt>();
    let mut ports = Device::<Unstaged> {
        visit,
        context,
        ..Device::new(|| None)
    };
    match receipt.admit(&mut ports, visit.is_some() && out.is_null()) {
        Admission::Borrowed => return true,
        Admission::Expired => return false,
        Admission::Current => {}
    }
    let Some(item) = Detached::capture(receipt, repeat) else {
        return false;
    };
    let operations = if item.page.can_release_pixels() {
        &REPEATED
    } else {
        &ONCE
    };
    deliver(
        DetachedRows::adopt(Box::into_raw(item).cast(), operations),
        visit,
        context,
        out,
    )
}

/// Give captured rows to `out`, or lend them for one visit.
pub(in crate::app::epub) unsafe fn deliver(
    mut rows: DetachedRows,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    if !out.is_null() {
        let (owner, operations) = rows.take();
        xp_native_splash_adopt(out, owner, operations);
        return true;
    }
    let Some(visit) = visit else {
        return false;
    };
    let scratch = rows.redraw_scratch();
    let mut view = Rows {
        owner: ptr::from_mut(&mut rows).cast(),
        paint: xp_toolbar_paint,
        popup: None,
        scratch,
    };
    visit(context, &mut view);
    true
}

#[no_mangle]
unsafe extern "C" fn xp_toolbar_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    let band = (*raw.cast::<DetachedRows>()).band(first, count);
    if band.is_null() {
        return false;
    }
    if out.cast_const() != band {
        let bytes = count as usize * BandGeometry::current().stride;
        ptr::copy_nonoverlapping(band, out, bytes);
    }
    true
}

/// The page gives this operation an exclusive strip. Paint the toolbar into it.
#[no_mangle]
unsafe extern "C" fn xp_toolbar_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let item = &*raw.cast::<Detached>();
    let strip = item.page.band(first, count).cast_mut();
    let Some(plan) = item.overlay.as_ref().filter(|_| !strip.is_null()) else {
        return ptr::null();
    };
    if replay_over(plan, &item.target, strip, first, count) {
        strip
    } else {
        ptr::null()
    }
}
/// Paint a recorded overlay above the rows that `strip` already holds.
#[inline(never)]
pub(super) unsafe fn replay_over(
    plan: &Plan,
    target: &GlyphTarget,
    strip: *mut u8,
    first: i32,
    count: i32,
) -> bool {
    let band = GlyphTarget {
        buffer: strip,
        buffer_len: (count * target.stride) as u32,
        origin_y: first,
        rows: count,
        strip: 1,
        ..ptr::read(target)
    };
    xp_ui_plan_replay(plan, &band)
}
#[no_mangle]
unsafe extern "C" fn xp_toolbar_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Detached>()));
}
/// Rebuild the page only. The recorded toolbar stays valid without the reader.
#[no_mangle]
unsafe extern "C" fn xp_toolbar_prepare(raw: Raw) -> bool {
    (*raw.cast::<Detached>()).page.prepare()
}
#[no_mangle]
unsafe extern "C" fn xp_toolbar_release_pixels(raw: Raw) {
    (*raw.cast::<Detached>()).page.release_pixels();
}
#[no_mangle]
unsafe extern "C" fn xp_toolbar_plan_bytes(raw: Raw) -> usize {
    (*raw.cast::<Detached>()).plan_bytes()
}
