//! Action messages and progress above a reader page.
//!
//! The renderer stores the root replay of a reader. That root lends the page
//! with its committed labels on top and accepts one more label or a progress
//! step. The render lock covers every call here except the detached tables.
use super::pages::Strip;
use crate::{
    app::{
        self,
        epub::{
            abi::XpEpubLeaves,
            band_geometry::BandGeometry,
            book_owner::log,
            render_resources::{
                physical::{Physical, Query},
                ActionLabels,
            },
        },
        popup::{self, Facts},
        scene::list::{xp_native_splash_adopt, Operations, Replay, Rows, Use},
        stable_owner::allocate,
        text_paint::XP_APP_TEXT_FACTS,
    },
    display_source::DisplaySource,
    font_runtime::screen::{self, PixelCheck, ScreenPixels},
    page_render::direct::{xp_native_render_target, Target},
    ui_plan::{
        files, xp_ui_plan_bytes, xp_ui_plan_create, xp_ui_plan_ready, xp_ui_plan_replay, Plan,
    },
};
use alloc::boxed::Box;
use core::{
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};
use xp_core::glyph::GlyphTarget;

extern crate alloc;

type Raw = *mut c_void;
extern "C" {
    fn freeink_x3_abandon_band();
}
const BUDGET: usize = 24 * 1024;
const NO_PROGRESS: u8 = u8::MAX;

/// One reader and the two callbacks that replay it.
pub(in crate::app::epub) struct Source {
    pub(in crate::app::epub) owner: Raw,
    /// The renderer stores this callback again after a completed label update.
    pub(in crate::app::epub) root: Replay,
    /// Lends the page without its labels.
    pub(in crate::app::epub) page: Replay,
    pub(in crate::app::epub) labels: ActionLabels,
    /// Only flash strings and their progress survive the update.
    pub(in crate::app::epub) remember: unsafe fn(Raw, &ActionLabels) -> bool,
}

/// The renderer's PresentationSource.
#[repr(C)]
pub(super) struct Root {
    pub(super) owner: Raw,
    pub(super) replay: Replay,
}

/// PopupRequest in PresentationSource.h. The label popups all use one fast refresh.
#[repr(C)]
struct Request {
    message: *const u8,
    bounds: *const [i32; 4],
    progress: i32,
    _refresh: unsafe extern "C" fn(Raw),
    options: *const c_void,
}

/// DetachedRows in PresentationSource.h.
#[repr(C)]
pub(in crate::app::epub) struct DetachedRows {
    allow_changed_source: bool,
    for_sleep: bool,
    owner: Raw,
    operations: *const Operations,
}

// Kept heap blocks: the former label frame, detached owner and plan arrays.
const FRAME_BYTES: usize = 248;
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Request>() == 20 && size_of::<Root>() == 8);
    assert!(size_of::<DetachedRows>() == 12);
    assert!(core::mem::offset_of!(DetachedRows, allow_changed_source) == 0);
    assert!(core::mem::offset_of!(DetachedRows, owner) == 4);
    assert!(core::mem::offset_of!(DetachedRows, operations) == 8);
    assert!(size_of::<ActionLabels>() == 12);
    assert!(size_of::<Storage>() == FRAME_BYTES && size_of::<Detached>() == 36);
    assert!(size_of::<Slots<1>>() == 8 && size_of::<Slots<2>>() == 12);
};

/// `out` is the caller's DetachedRows. The result tells if a later file may replace the page.
pub(in crate::app::epub) unsafe fn allows_changed_source(out: Raw) -> bool {
    (*out.cast::<DetachedRows>()).allow_changed_source
}

impl DetachedRows {
    pub(in crate::app::epub) const EMPTY: Self = Self {
        allow_changed_source: false,
        for_sleep: false,
        owner: ptr::null_mut(),
        operations: ptr::null(),
    };
    /// `owner` stays valid until these rows call the release operation.
    pub(in crate::app::epub) unsafe fn adopt(owner: Raw, operations: &'static Operations) -> Self {
        Self {
            owner,
            operations,
            ..Self::EMPTY
        }
    }
    /// The caller now owns the frame and its release operation.
    pub(in crate::app::epub) fn take(self) -> (Raw, *const Operations) {
        let rows = core::mem::ManuallyDrop::new(self);
        (rows.owner, rows.operations)
    }
    unsafe fn operations(&self) -> Option<&'static Operations> {
        self.operations.as_ref()
    }
    pub(in crate::app::epub) unsafe fn band(&self, first: i32, count: i32) -> *const u8 {
        self.operations()
            .map_or(ptr::null(), |o| (o.band)(self.owner, first, count))
    }
    pub(in crate::app::epub) unsafe fn redraw_scratch(&self) -> *mut u8 {
        self.operations()
            .and_then(|o| o.scratch)
            .map_or(ptr::null_mut(), |f| f(self.owner))
    }
    pub(in crate::app::epub) unsafe fn can_release_pixels(&self) -> bool {
        self.operations()
            .is_some_and(|o| o.release_pixels.is_some())
    }
    pub(in crate::app::epub) unsafe fn prepare(&mut self) -> bool {
        let Some(operations) = self.operations() else {
            return false;
        };
        if operations.prepare.is_none_or(|f| f(self.owner)) {
            return true;
        }
        self.reset();
        false
    }
    unsafe fn plan_bytes(&self) -> usize {
        self.operations()
            .and_then(|o| o.bytes)
            .map_or(0, |f| f(self.owner))
    }
    pub(in crate::app::epub) unsafe fn release_pixels(&mut self) {
        if let Some(f) = self.operations().and_then(|o| o.release_pixels) {
            f(self.owner);
        }
    }
    unsafe fn reset(&mut self) {
        if let Some(operations) = self.operations() {
            (operations.release)(self.owner);
        }
        self.owner = ptr::null_mut();
        self.operations = ptr::null();
    }
}
impl Drop for DetachedRows {
    fn drop(&mut self) {
        unsafe { self.reset() };
    }
}

/// The page below the labels. The owner of the frame keeps it alive.
enum Page {
    Live(*const Rows),
    Detached(*const DetachedRows),
}
impl Page {
    unsafe fn paint(&self, out: *mut u8, first: i32, count: i32, bytes: usize) -> bool {
        match *self {
            Self::Live(rows) => ((*rows).paint)((*rows).owner, out, first, count),
            Self::Detached(rows) => {
                let band = (*rows).band(first, count);
                if band.is_null() {
                    return false;
                }
                ptr::copy_nonoverlapping(band, out, bytes);
                true
            }
        }
    }
}

// An array of plan owners with its element count, as C++ allocated it.
#[repr(C)]
struct Slots<const N: usize> {
    _count: usize,
    plans: [Option<Box<Plan>>; N],
}
enum Plans {
    None,
    One(Box<Slots<1>>),
    Two(Box<Slots<2>>),
}
impl Plans {
    fn slots(&self) -> &[Option<Box<Plan>>] {
        match self {
            Self::None => &[],
            Self::One(s) => &s.plans,
            Self::Two(s) => &s.plans,
        }
    }
    fn slots_mut(&mut self) -> &mut [Option<Box<Plan>>] {
        match self {
            Self::None => &mut [],
            Self::One(s) => &mut s.plans,
            Self::Two(s) => &mut s.plans,
        }
    }
    unsafe fn reserve(&mut self, count: usize) -> bool {
        if self.slots().len() >= count {
            return true;
        }
        let first = |old: &mut Self| old.slots_mut().first_mut().and_then(Option::take);
        *self = if count == 1 {
            let Some(new) = allocate(|p: *mut Slots<1>| {
                p.write(Slots {
                    _count: 1,
                    plans: [None],
                });
            }) else {
                return false;
            };
            Self::One(new)
        } else {
            let Some(mut new) = allocate(|p: *mut Slots<2>| {
                p.write(Slots {
                    _count: 2,
                    plans: [None, None],
                });
            }) else {
                return false;
            };
            new.plans[0] = first(self);
            Self::Two(new)
        };
        true
    }
    // The heap header, element count and owners also count against the budget.
    unsafe fn bytes(&self) -> usize {
        let slots = self.slots();
        if slots.is_empty() {
            return 0;
        }
        slots
            .iter()
            .flatten()
            .map(|p| xp_ui_plan_bytes(p))
            .sum::<usize>()
            + 8
            + size_of::<usize>()
            + size_of_val(slots)
    }
}

/// The labels in recorded form, one strip and the source that feeds the panel.
struct Frame {
    installed: bool,
    inverted: bool,
    page: Page,
    plans: Plans,
    count: usize,
    // The page may already hold a part of the composite budget.
    underlay: usize,
    strip: Strip,
    target: GlyphTarget,
    generation: u32,
    calls: u32,
    completed: usize,
    source: MaybeUninit<DisplaySource>,
}
#[repr(C)]
struct Storage {
    frame: Frame,
    _reserved: [MaybeUninit<u8>; FRAME_BYTES - size_of::<Frame>()],
}

fn epub() -> &'static XpEpubLeaves {
    app::app().unwrap().epub
}

#[inline(never)]
unsafe fn target() -> Target {
    let mut page = MaybeUninit::uninit();
    xp_native_render_target(page.as_mut_ptr());
    page.assume_init()
}
#[inline(never)]
unsafe fn orientation() -> u8 {
    target().glyphs.orientation
}

unsafe fn fonts() -> *const crate::font_registry::Owner {
    app::app().unwrap().resources.font_owner.get().cast()
}
unsafe fn generation() -> u32 {
    (*(*fonts()).registry.generation).load(Ordering::Acquire)
}

unsafe fn facts() -> Facts {
    let mut facts = Facts::default();
    (app::app().unwrap().resources.popup_facts)(&mut facts);
    facts
}

impl Storage {
    /// Reserve the frame before its strip, so a refused block changes nothing.
    #[inline(never)]
    unsafe fn new(page: Page, underlay: usize) -> Option<Box<Self>> {
        let slot = allocate(|_: *mut MaybeUninit<Self>| {})?;
        let page_target = target();
        let t = &page_target.glyphs;
        let g = BandGeometry::current();
        if t.width != g.width as i32
            || t.height != g.height as i32
            || t.stride != g.stride as i32
            || t.strip != 0
            || t.scanning != 0
            || t.plane != 0
        {
            return None;
        }
        let inverted = epub().query(Query::Inverted) != 0;
        let generation = generation();
        let strip = Strip::new()?;
        Some(Box::write(
            slot,
            Self {
                frame: Frame {
                    installed: false,
                    inverted,
                    page,
                    plans: Plans::None,
                    count: 0,
                    underlay: underlay.min(BUDGET),
                    strip,
                    target: page_target.glyphs,
                    generation,
                    calls: 0,
                    completed: 0,
                    source: MaybeUninit::uninit(),
                },
                _reserved: [MaybeUninit::uninit(); FRAME_BYTES - size_of::<Frame>()],
            },
        ))
    }
}

impl Frame {
    unsafe fn bytes(&self) -> usize {
        self.underlay + self.plans.bytes()
    }

    /// Empty one place and create its plan. The result may be null; no result means
    /// that the budget or the array refused. Apart from `record` to keep its frame small.
    #[inline(never)]
    unsafe fn blank(&mut self, index: usize) -> Option<*mut Plan> {
        // The array itself must fit before it is allocated.
        if self.plans.slots().len() <= index {
            let array = 8 + (index + 2) * size_of::<usize>();
            if self.bytes() + array > BUDGET || !self.plans.reserve(index + 1) {
                return None;
            }
        }
        self.plans.slots_mut()[index] = None;
        let used = self.bytes();
        if used >= BUDGET {
            return None;
        }
        let g = BandGeometry::current();
        Some(xp_ui_plan_create(
            g.width as u16,
            g.height as u16,
            BUDGET - used,
        ))
    }

    /// Record one label in its own plan. Refusal keeps the plans below it.
    #[inline(never)]
    unsafe fn record(&mut self, labels: &ActionLabels, index: usize) -> bool {
        let Some(raw) = self.blank(index) else {
            return false;
        };
        let plan = NonNull::new(raw).map(|p| Box::from_raw(p.as_ptr()));
        let Some(plan) = record(plan, labels, index, &mut self.generation) else {
            return false;
        };
        self.plans.slots_mut()[index] = Some(plan);
        true
    }

    #[inline(always)]
    unsafe fn labels(&mut self, labels: &ActionLabels) -> bool {
        for index in 0..labels.count() {
            if !self.record(labels, index) {
                return false;
            }
            self.count += 1;
        }
        true
    }

    unsafe fn paint(&self, out: *mut u8, first: i32, count: i32) -> bool {
        let height = self.target.height;
        if out.is_null() || first < 0 || count <= 0 || count > height || first > height - count {
            return false;
        }
        let bytes = (self.target.stride * count) as usize;
        if !self.page.paint(out, first, count, bytes) {
            return false;
        }
        self.overlay(out, first, count, bytes)
    }
    // The page paint is the deeper call. Keep this target off its stack.
    #[inline(never)]
    unsafe fn overlay(&self, out: *mut u8, first: i32, count: i32, bytes: usize) -> bool {
        let band = GlyphTarget {
            buffer: out,
            buffer_len: bytes as u32,
            origin_y: first,
            rows: count,
            strip: 1,
            ..ptr::read(&self.target)
        };
        self.plans
            .slots()
            .iter()
            .take(self.count)
            .all(|plan| plan.as_ref().is_some_and(|p| xp_ui_plan_replay(p, &band)))
    }
    unsafe fn first_band(&self) -> bool {
        let g = BandGeometry::current();
        self.paint(self.strip.pixels(), g.first() as i32, g.first_rows() as i32)
    }

    /// The display borrows the source until this frame drops.
    #[inline(never)]
    unsafe fn install(&mut self) -> bool {
        let leaves = epub();
        if self.inverted != (leaves.query(Query::Inverted) != 0) || self.generation != generation()
        {
            return false;
        }
        let g = BandGeometry::current();
        let scratch = self.strip.pixels();
        let frame = ptr::from_mut(self);
        let source = (*frame).source.write(DisplaySource {
            struct_size: size_of::<DisplaySource>() as u32,
            ctx: frame.cast(),
            scratch,
            capacity: (g.stride * super::pages::ROWS) as u32,
            rows: super::pages::ROWS as u16,
            width: g.width as u16,
            paint: Some(xp_reader_action_feed),
        });
        self.installed = leaves.source(source);
        if self.installed && self.generation != generation() {
            leaves.source(ptr::null_mut());
            self.installed = false;
        }
        self.installed
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        if self.installed {
            epub().source(ptr::null_mut());
        }
    }
}

impl ActionLabels {
    fn count(&self) -> usize {
        self.messages.iter().take_while(|m| !m.is_null()).count()
    }
    fn percent(&self, index: usize) -> Option<u8> {
        (self.progress[index] != NO_PROGRESS).then_some(self.progress[index])
    }
    // Labels are flash strings or stay alive for the whole request.
    unsafe fn text(&self, index: usize) -> &[u8] {
        CStr::from_ptr(self.messages[index].cast()).to_bytes()
    }
}

#[inline(always)]
unsafe fn draw(facts: &Facts, labels: &ActionLabels, index: usize, plan: &mut Plan) {
    let text = labels.text(index);
    let bounds = popup::label_bounds(facts, text);
    popup::record_label(facts, bounds, text, labels.percent(index), plan);
}

/// An SD interface font binds its glyphs with the plan. A built-in font only
/// has to stay resident while the label is recorded.
unsafe fn record(
    plan: Option<Box<Plan>>,
    labels: &ActionLabels,
    index: usize,
    captured: &mut u32,
) -> Option<Box<Plan>> {
    let fonts = fonts();
    let facts = facts();
    if crate::font_sd::control(fonts)
        .face(facts.layout.font)
        .is_none()
    {
        let mut plan = plan?;
        let pin = PixelCheck::begin(fonts)?;
        let scanned = generation();
        draw(&facts, labels, index, &mut plan);
        pin.finish()?;
        return (scanned == generation() && xp_ui_plan_ready(&plan)).then_some(plan);
    }
    if !files::xp_font_files_begin(fonts) {
        return None;
    }
    let recorded = plan.and_then(|mut plan| {
        let scanned = generation();
        draw(&facts, labels, index, &mut plan);
        let pixels = if scanned == *captured && scanned == generation() {
            ptr::from_mut(&mut *plan).cast()
        } else {
            ptr::null_mut()
        };
        const KERNING: u8 = 1;
        match screen::xp_font_screen_load_pixels(fonts, KERNING, pixels) {
            ScreenPixels::Bound => {}
            ScreenPixels::Degraded => log::message(
                epub(),
                1,
                b"FBF",
                format_args!("Popup used built-in glyphs for unavailable SD characters"),
            ),
            _ => return None,
        }
        *captured = generation();
        xp_ui_plan_ready(&plan).then_some(plan)
    });
    files::xp_font_files_cancel(fonts);
    recorded
}

/// One synchronous visitor over the page and its labels.
struct Live<'a> {
    source: &'a Source,
    visit: unsafe extern "C" fn(Raw, *mut Rows),
    context: Raw,
    page: *const Rows,
    frame: Option<Box<Storage>>,
    delivered: bool,
}
impl Live<'_> {
    /// The page with its present labels. Runs before the visitor gets the rows.
    unsafe fn prepare(&mut self) -> bool {
        let Some(mut storage) = Storage::new(Page::Live(self.page), 0) else {
            return false;
        };
        if !storage.frame.labels(&self.source.labels) {
            return false;
        }
        self.frame = Some(storage);
        true
    }

    /// The request as the next labels and the index that it changes.
    unsafe fn next(&self, request: &Request) -> Option<(ActionLabels, usize)> {
        if !request.options.is_null() {
            return None;
        }
        let mut next = self.source.labels;
        let count = next.count();
        if !request.message.is_null() {
            *next.messages.get_mut(count)? = request.message;
            next.progress[count] = NO_PROGRESS;
            return Some((next, count));
        }
        let index = count.checked_sub(1)?;
        let progress = u8::try_from(request.progress).ok().filter(|p| *p <= 100)?;
        if next.percent(index).is_some_and(|old| progress < old)
            || !same_box(next.text(index), &*request.bounds)
        {
            return None;
        }
        next.progress[index] = progress;
        Some((next, index))
    }

    #[inline(never)]
    unsafe fn popup(&mut self, request: &Request) -> bool {
        let Some((next, index)) = self.next(request) else {
            return false;
        };
        // A page with labels already has its frame here.
        if self.frame.is_none() {
            self.frame = Storage::new(Page::Live(self.page), 0);
        }
        let Some(storage) = self.frame.as_mut() else {
            return false;
        };
        let frame = &mut storage.frame;
        if !frame.record(&next, index) {
            return false;
        }
        frame.count = index + 1;
        if !frame.first_band() || !frame.install() {
            return false;
        }
        let app = app::app().unwrap();
        (app.resources.refresh)(xp_ui::scene::Refresh::Fast as u8);
        // A partial transfer or a label in RAM must not outlive this update.
        if frame.completed == BandGeometry::current().height
            && (XP_APP_TEXT_FACTS.flash)(next.messages[index])
            && (self.source.remember)(self.source.owner, &next)
        {
            publish(self.source.owner, self.source.root);
        }
        log::message(
            app.epub,
            2,
            b"FBF",
            format_args!("Reader action popup bands={}", frame.calls),
        );
        true
    }
}

#[inline(never)]
unsafe fn same_box(text: &[u8], drawn: &[i32; 4]) -> bool {
    let b = popup::label_bounds(&facts(), text);
    [b.x, b.y, b.w, b.h] == *drawn
}

/// Store the root of a completed reader update in the renderer.
pub(super) unsafe fn publish(owner: Raw, replay: Replay) -> bool {
    let mut root = Root { owner, replay };
    super::xp_native_reader_source(ptr::from_mut(&mut root).cast(), 1)
}

/// Labels above detached rows. They can outlive the lock and the reader.
struct Detached {
    // Drop the pixels before the page below them.
    frame: Option<Box<Storage>>,
    page: DetachedRows,
    labels: ActionLabels,
    orientation: u32,
    _reserved: MaybeUninit<u32>,
}
impl Detached {
    unsafe fn prepare(&mut self) -> bool {
        if self.frame.is_some() {
            return true;
        }
        if !self.page.prepare() {
            return false;
        }
        let page = Page::Detached(&self.page);
        // The current screen may already use another orientation.
        let previous = orientation();
        let turn = epub().render_orientation;
        turn(self.orientation as u8);
        let mut storage = Storage::new(page, self.page.plan_bytes());
        if storage
            .as_mut()
            .is_some_and(|s| !s.frame.labels(&self.labels))
        {
            storage = None;
        }
        turn(previous);
        self.frame = storage;
        self.frame.is_some()
    }
}

static ONCE: Operations = Operations {
    band: xp_reader_action_band,
    release: xp_reader_action_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: Some(xp_reader_action_bytes),
    all_prepared: false,
};
static REPEATED: Operations = Operations {
    prepare: Some(xp_reader_action_prepare),
    release_pixels: Some(xp_reader_action_release_pixels),
    ..ONCE
};

/// Lend or detach a page with its labels. The caller holds the render lock and
/// keeps the owner alive for this call.
pub(in crate::app::epub) unsafe fn replay(
    source: &Source,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if out.is_null() {
        let Some(visit) = visit else {
            return false;
        };
        let mut live = Live {
            source,
            visit,
            context,
            page: ptr::null(),
            frame: None,
            delivered: false,
        };
        let raw = ptr::from_mut(&mut live).cast();
        return (source.page)(
            source.owner,
            Some(xp_reader_action_visit),
            raw,
            ptr::null_mut(),
            false,
        ) && live.delivered;
    }
    if source.labels.count() == 0 {
        return (source.page)(source.owner, None, ptr::null_mut(), out, repeat);
    }
    detach(source, out, repeat)
}

#[inline(never)]
unsafe fn detach(source: &Source, out: Raw, repeat: bool) -> bool {
    let orientation = orientation().into();
    let Some(mut item) = allocate(|p: *mut Detached| {
        p.write(Detached {
            frame: None,
            page: DetachedRows::EMPTY,
            labels: source.labels,
            orientation,
            _reserved: MaybeUninit::uninit(),
        });
    }) else {
        return false;
    };
    item.page.allow_changed_source = allows_changed_source(out);
    let page = ptr::from_mut(&mut item.page).cast();
    if !(source.page)(source.owner, None, ptr::null_mut(), page, repeat) || !item.prepare() {
        return false;
    }
    // A page that owns only frozen pixels cannot be kept across two sleep updates.
    let repeated = repeat && item.page.can_release_pixels();
    let operations = if repeated { &REPEATED } else { &ONCE };
    xp_native_splash_adopt(out, Box::into_raw(item).cast(), operations);
    true
}

#[no_mangle]
unsafe extern "C" fn xp_reader_action_visit(raw: Raw, rows: *mut Rows) {
    let live = raw.cast::<Live<'_>>();
    (*live).page = rows;
    if (*live).source.labels.count() != 0 && !(*live).prepare() {
        return;
    }
    let mut view = Rows {
        owner: raw,
        paint: xp_reader_action_paint,
        popup: Some(xp_reader_action_popup),
        scratch: ptr::null_mut(),
    };
    ((*live).visit)((*live).context, &mut view);
    (*live).delivered = true;
}
#[no_mangle]
unsafe extern "C" fn xp_reader_action_paint(raw: Raw, out: *mut u8, first: i32, n: i32) -> bool {
    let live = raw.cast::<Live<'_>>();
    match (*live).frame.as_ref() {
        Some(storage) => storage.frame.paint(out, first, n),
        None => Page::Live((*live).page).paint(out, first, n, 0),
    }
}
#[no_mangle]
unsafe extern "C" fn xp_reader_action_popup(raw: Raw, request: *const c_void) -> bool {
    (*raw.cast::<Live<'_>>()).popup(&*request.cast::<Request>())
}

// The first strip is ready before the transfer starts.
#[no_mangle]
unsafe extern "C" fn xp_reader_action_feed(raw: Raw, dest: *mut u8, y: u16, n: u16) -> u32 {
    let frame = &mut *raw.cast::<Frame>();
    let g = BandGeometry::current();
    let (first, count) = (usize::from(y), usize::from(n));
    let valid = dest == frame.strip.pixels()
        && (1..=super::pages::ROWS).contains(&count)
        && first + count <= g.height
        && if frame.calls == 0 {
            first == g.first() && count == g.first_rows()
        } else {
            frame.paint(dest, y.into(), n.into())
        };
    if !valid {
        // The X4 controller closes a refused window itself.
        if g.width != 800 || epub().query(Query::IsUc8279) == 0 {
            freeink_x3_abandon_band();
        }
        return 1;
    }
    let offset = if g.first() == 0 {
        first
    } else {
        g.height - first - count
    };
    if offset == frame.completed {
        frame.completed += count;
    }
    if frame.inverted {
        for byte in core::slice::from_raw_parts_mut(dest, count * g.stride) {
            *byte = !*byte;
        }
    }
    frame.calls += 1;
    0
}

#[no_mangle]
unsafe extern "C" fn xp_reader_action_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let frame = &(*raw.cast::<Detached>()).frame.as_ref().unwrap().frame;
    let strip = frame.strip.pixels();
    if frame.paint(strip, first, count) {
        strip
    } else {
        ptr::null()
    }
}
#[no_mangle]
unsafe extern "C" fn xp_reader_action_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Detached>()));
}
#[no_mangle]
unsafe extern "C" fn xp_reader_action_prepare(raw: Raw) -> bool {
    (*raw.cast::<Detached>()).prepare()
}
#[no_mangle]
unsafe extern "C" fn xp_reader_action_release_pixels(raw: Raw) {
    let item = &mut *raw.cast::<Detached>();
    item.frame = None;
    item.page.release_pixels();
}
#[no_mangle]
unsafe extern "C" fn xp_reader_action_bytes(raw: Raw) -> usize {
    (*raw.cast::<Detached>())
        .frame
        .as_ref()
        .map_or(0, |s| s.frame.bytes())
}
