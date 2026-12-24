//! A list with up to two popups on the panel, or lent to a later update.
//!
//! No screen uses this frame yet. A screen shows its list with `show`, keeps the
//! receipt, publishes its own source and answers a replay with `replay`.
//!
//! The recorder must draw into the plan it gets. A recorder that draws through the
//! native renderer opens a recording scope itself. The caller holds the render lock.
extern crate alloc;
use super::{
    freeink_x3_abandon_band,
    layers::{self, Entry, Kept, Panel, Raw as Shared, Receipt, Refusal, Request, Stack, BUDGET},
    record::{self, Below},
    target, xp_native_source_publish, xp_native_splash_adopt, Operations, Rows, Use,
};
use crate::{
    app::{
        column_damage::{xp_app_column_damage, History, Window},
        epub::{
            band_geometry::BandGeometry,
            book_owner::log,
            display::{Physical, Query},
            option_popup::layer as options,
        },
        popup::{self, Facts},
        stable_owner::allocate,
        text_paint::XP_APP_TEXT_FACTS,
        App,
    },
    display_source::{DisplayHomeSource, DisplaySource},
    font_registry::Owner,
    page_render::direct::Target,
    ui_plan::{xp_ui_plan_replay, Plan, Recorder},
};
use alloc::boxed::Box;
use core::{
    alloc::Layout,
    ffi::{c_void, CStr},
    mem::{size_of, MaybeUninit},
    ptr::{self, NonNull},
};
use xp_core::glyph::GlyphTarget;
use xp_ui::scene::{Kind, Refresh, Scene};

type Raw = *mut c_void;
const LIST_WINDOW: u8 = 2;

/// What the popups above a list have to preserve.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Underlay {
    Standard,
    /// The header below shows live battery and clock digits.
    StatusDigits,
    Bookmarks,
    Settings,
}

/// The properties of one list screen.
#[derive(Clone, Copy)]
pub(in crate::app) struct Style {
    pub(in crate::app) underlay: Underlay,
    /// The scene itself is drawn in white on black.
    pub(in crate::app) invert: bool,
}

/// The published picture of a list. Its owner keeps the address until the
/// renderer forgets the source.
pub(in crate::app) struct Published<'a> {
    pub(in crate::app) receipt: &'a mut Receipt,
    /// The PresentationSource that a completed popup publishes again. Null keeps
    /// the popups of this picture private and skips their check.
    pub(in crate::app) source: *const c_void,
}

/// PopupRequest in PresentationSource.h.
#[repr(C)]
struct PopupRequest {
    message: *const u8,
    bounds: *const [i32; 4],
    progress: i32,
    refresh: unsafe extern "C" fn(Raw),
    options: Shared,
}

/// One strip of 80 rows. Its block has the size and the heap of the native strip.
struct Strip(NonNull<u8>);
impl Strip {
    fn layout() -> Layout {
        Layout::array::<u8>(BandGeometry::current().stride * layers::ROWS).unwrap()
    }
    fn new() -> Option<Self> {
        NonNull::new(unsafe { alloc::alloc::alloc(Self::layout()) }).map(Self)
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        unsafe { alloc::alloc::dealloc(self.0.as_ptr(), Self::layout()) };
    }
}

struct Device {
    app: &'static App,
    fonts: *const Owner,
    native: Raw,
    strip: Strip,
    target: GlyphTarget,
    generation: u32,
    style: Style,
    history: *mut History,
    source: MaybeUninit<DisplayHomeSource>,
}
type Frame = layers::Frame<Device>;

// The former native frame and detached owner had these heap blocks.
const FRAME_BYTES: usize = 248;
const FROZEN_BYTES: usize = 76;
#[repr(C)]
struct Storage {
    frame: Frame,
    _reserved: [MaybeUninit<u8>; FRAME_BYTES - size_of::<Frame>()],
}
/// The recorded picture without its update. It can outlive the render lock.
struct Picture {
    stack: Stack<Box<Plan>>,
    strip: Strip,
    target: GlyphTarget,
}
#[repr(C)]
struct Frozen {
    picture: Picture,
    _reserved: [MaybeUninit<u8>; FROZEN_BYTES - size_of::<Picture>()],
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Storage>() == FRAME_BYTES && size_of::<Frozen>() == FROZEN_BYTES);
    assert!(size_of::<PopupRequest>() == 20);
};

fn note(message: &[u8]) {
    unsafe { super::log_failure(message) }
}

unsafe fn facts(app: &App) -> Facts {
    let mut facts = Facts::default();
    (app.resources.popup_facts)(&mut facts);
    facts
}

/// Replay one plan into rows of the caller.
#[inline(never)]
unsafe fn replay_plan(
    target: &GlyphTarget,
    plan: &Plan,
    out: *mut u8,
    first: usize,
    rows: usize,
) -> bool {
    let band = GlyphTarget {
        buffer: out,
        buffer_len: rows as u32 * target.stride as u32,
        origin_y: first as i32,
        rows: rows as i32,
        strip: 1,
        ..ptr::read(target)
    };
    xp_ui_plan_replay(plan, &band)
}

fn panel() -> Panel {
    let g = BandGeometry::current();
    Panel {
        height: g.height,
        stride: g.stride,
        forward: g.first() == 0,
    }
}

impl Device {
    fn is(&self, query: Query) -> bool {
        self.app.epub.query(query) != 0
    }
    /// The X3 with a UC8279d. The same controller name on an X4 is another panel.
    fn uc8279d(&self) -> bool {
        self.target.width == 792 && self.is(Query::IsUc8279)
    }
    unsafe fn page(&self) -> Target {
        Target {
            glyphs: ptr::read(&self.target),
            fonts: self.fonts,
            native: self.native,
            inverted: 0,
        }
    }
}

impl layers::Ports for Device {
    type Plan = Box<Plan>;
    fn panel(&self) -> Panel {
        panel()
    }
    fn pixels(&self) -> bool {
        self.uc8279d()
    }
    fn windowed(&self) -> bool {
        const PORTRAIT: u8 = 0;
        self.target.orientation == PORTRAIT && (self.is(Query::DirectToolbar) || self.uc8279d())
    }
    fn strip(&self) -> *mut u8 {
        self.strip.0.as_ptr()
    }
    unsafe fn replay(&self, plan: &Box<Plan>, out: *mut u8, first: usize, rows: usize) -> bool {
        replay_plan(&self.target, plan, out, first, rows)
    }

    #[inline(never)]
    unsafe fn record(
        &mut self,
        entry: &Entry,
        budget: usize,
        partial: &mut bool,
    ) -> Result<Box<Plan>, Refusal> {
        let resources = self.app.resources;
        let header: &CStr = match self.style.underlay {
            Underlay::StatusDigits => c"0123456789%: APM",
            _ => c"0",
        };
        let below = Below {
            font: options::ui_font(),
            keep_list: match self.style.underlay {
                Underlay::Bookmarks => true,
                Underlay::Settings => matches!(entry, Entry::Options(..)),
                _ => false,
            },
            header: Some(header),
        };
        let page = self.page();
        let mut generation = self.generation;
        let app = self.app;
        let plan = record::popup(
            &page,
            budget,
            &below,
            &mut generation,
            partial,
            note,
            &mut |plan| match *entry {
                Entry::Message(text, value) => label(app, text, value, plan),
                Entry::Options(widget, selection) => {
                    options::live(resources, plan, widget, selection.into())
                }
                Entry::Saved(dialog, selection) => {
                    options::saved(resources, plan, dialog, selection.into(), true)
                }
            },
        )?;
        self.generation = generation;
        Ok(plan)
    }

    unsafe fn bounds(&mut self, message: *const u8) -> [i32; 4] {
        let facts = facts(self.app);
        let text = CStr::from_ptr(message.cast()).to_bytes();
        let b = record::measured(self.fonts, options::ui_font(), || {
            popup::label_bounds(&facts, text)
        });
        [b.x, b.y, b.w, b.h]
    }

    unsafe fn install(&mut self, frame: *mut Frame) -> Result<(), Refusal> {
        let leaves = self.app.epub;
        if (*frame).wire_inverted != self.is(Query::Inverted)
            || record::generation(self.fonts) != self.generation
        {
            return Err(Refusal::Stale);
        }
        let g = BandGeometry::current();
        let source = self.source.write(DisplayHomeSource {
            source: DisplaySource {
                struct_size: size_of::<DisplaySource>() as u32,
                ctx: frame.cast(),
                scratch: self.strip.0.as_ptr(),
                capacity: (g.stride * layers::ROWS) as u32,
                rows: layers::ROWS as u16,
                width: g.width as u16,
                paint: Some(feed),
            },
            previous: 0,
            current: 0,
            first: 0,
            end: 0,
        });
        if !leaves.source(ptr::from_mut(source).cast()) {
            return Err(Refusal::Display);
        }
        if record::generation(self.fonts) != self.generation {
            leaves.source(ptr::null_mut());
            return Err(Refusal::Stale);
        }
        Ok(())
    }

    unsafe fn detach(&mut self) {
        self.app.epub.source(ptr::null_mut());
    }

    unsafe fn window(&mut self, screen: u8, plan: &Box<Plan>, seed: u32) {
        // Only the list has a history of its own.
        let history = if screen == LIST_WINDOW {
            self.history.as_mut()
        } else {
            None
        };
        let mut window = Window::default();
        xp_app_column_damage(history, screen, Some(plan), seed, &mut window);
        let source = self.source.assume_init_mut();
        source.previous = window.previous;
        source.current = window.current;
        source.first = window.first;
        source.end = window.end;
        if window.current != 0 {
            source.source.struct_size = size_of::<DisplayHomeSource>() as u32;
        }
    }

    fn forget_window(&mut self) {
        // The frame was installed before this call.
        unsafe { self.source.assume_init_mut() }.previous = 0;
    }

    unsafe fn geometry(&mut self, widget: Shared) {
        options::publish(widget);
    }

    unsafe fn flash(&self, message: *const u8) -> bool {
        (XP_APP_TEXT_FACTS.flash)(message)
    }
}

/// Record a label and its bar. The font walks of both calls do not nest.
#[inline(never)]
unsafe fn label(app: &App, text: *const u8, value: i16, plan: &mut Plan) {
    let facts = facts(app);
    let text = CStr::from_ptr(text.cast()).to_bytes();
    let bounds = popup::label_bounds(&facts, text);
    // Below zero nothing is filled. No caller has more than 100 percent.
    let percent = (value != layers::NO_BAR).then_some(value.clamp(0, 255) as u8);
    popup::record_label(&facts, bounds, text, percent, plan);
}

impl Storage {
    /// Reserve the frame before its dependencies, as the native frame did.
    #[inline(never)]
    unsafe fn new(
        app: &'static App,
        scene: &Scene<'_>,
        recorder: &Recorder,
        style: Style,
        history: *mut History,
    ) -> Result<Box<Self>, Refusal> {
        let slot = allocate(|_: *mut MaybeUninit<Self>| {}).ok_or(Refusal::Memory)?;
        let inverted = app.epub.query(Query::Inverted) != 0;
        if app.epub.query(Query::UsesBandPath) == 0 {
            return Err(Refusal::Display);
        }
        if scene.commands.first().map(|c| c.kind) != Some(Kind::Clear as u8) {
            return Err(Refusal::Request);
        }
        let g = BandGeometry::current();
        let page = target();
        let t = &page.glyphs;
        if t.width != g.width as i32
            || t.height != g.height as i32
            || t.stride != g.stride as i32
            || t.strip != 0
            || t.scanning != 0
            || t.plane != 0
        {
            return Err(Refusal::Stale);
        }
        let strip = Strip::new().ok_or(Refusal::Memory)?;
        let view = crate::app::scene::wire(scene);
        let list = record::list(&page, &view, recorder, BUDGET, note)?;
        let device = Device {
            app,
            fonts: page.fonts,
            native: page.native,
            strip,
            target: page.glyphs,
            generation: list.generation,
            style,
            history,
            source: MaybeUninit::uninit(),
        };
        let stack = Stack::new(list.plan, style.invert, 0);
        Ok(Box::write(
            slot,
            Self {
                frame: Frame::new(device, stack, inverted, list.partial),
                _reserved: [MaybeUninit::uninit(); FRAME_BYTES - size_of::<Frame>()],
            },
        ))
    }
}

/// Show a list with one refresh and describe the completed picture.
///
/// No receipt means that the panel did not take every row. The caller publishes its
/// source after this call. `history` is the column history of the screen. Null uses
/// the shared one.
#[inline(never)]
pub(in crate::app) unsafe fn show(
    app: &'static App,
    scene: &Scene<'_>,
    recorder: &Recorder,
    style: Style,
    history: *mut History,
    refresh: Refresh,
) -> Result<Option<Receipt>, Refusal> {
    let mut owner = Storage::new(app, scene, recorder, style, history)?;
    let shown = owner
        .frame
        .show(scene.commands.len() as u16, Some(LIST_WINDOW), || {
            (app.resources.refresh)(refresh as u8)
        });
    owner.frame.detach();
    shown
}

/// Record a shown list again and lend it to `visit`, or give it to `out` with its
/// popups. A list that is not the picture of the receipt lends nothing.
///
/// `Ok(Some(_))` tells that the rows were lent, but the last read or popup of the
/// visitor was refused.
#[inline(never)]
pub(in crate::app) unsafe fn replay(
    app: &'static App,
    scene: &Scene<'_>,
    recorder: &Recorder,
    style: Style,
    published: Published<'_>,
    visit: Use,
    context: Raw,
    out: Raw,
) -> Result<Option<Refusal>, Refusal> {
    if scene.commands.len() != usize::from(published.receipt.commands) {
        return Err(Refusal::Changed);
    }
    let mut owner = Storage::new(app, scene, recorder, style, ptr::null_mut())?;
    owner.frame.reproduce(published.receipt)?;
    let Some(visit) = visit else {
        owner
            .frame
            .restore(published.receipt, !published.source.is_null())?;
        let slot = allocate(|_: *mut MaybeUninit<Frozen>| {}).ok_or(Refusal::Memory)?;
        let Storage { frame, .. } = *owner;
        let (device, stack) = frame.into_parts();
        let frozen = Box::write(
            slot,
            Frozen {
                picture: Picture {
                    stack,
                    strip: device.strip,
                    target: device.target,
                },
                _reserved: [MaybeUninit::uninit(); FROZEN_BYTES - size_of::<Picture>()],
            },
        );
        xp_native_splash_adopt(out, Box::into_raw(frozen).cast(), &PREPARED);
        return Ok(None);
    };
    let mut visitor = Visitor {
        frame: &mut owner.frame,
        published,
        refused: None,
    };
    let mut rows = Rows {
        owner: ptr::from_mut(&mut visitor).cast(),
        paint: visitor_paint,
        popup: Some(visitor_popup),
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    let refused = visitor.refused;
    owner.frame.detach();
    Ok(refused)
}

/// The rows of one synchronous visit.
struct Visitor<'a> {
    frame: &'a mut Frame,
    published: Published<'a>,
    refused: Option<Refusal>,
}

impl Visitor<'_> {
    unsafe fn popup(&mut self, request: &PopupRequest) -> Result<(), Refusal> {
        let Published { receipt, source } = &mut self.published;
        let next = if !request.options.is_null() {
            Request::Options(request.options, request.progress as i16)
        } else if !request.message.is_null() {
            Request::Message(request.message)
        } else {
            Request::Progress(&*request.bounds, request.progress)
        };
        let native = self.frame.ports.native;
        let lasting = self.frame.submit(receipt, &next, !source.is_null(), || {
            (request.refresh)(native)
        })?;
        if lasting && !source.is_null() {
            xp_native_source_publish(*source);
        }
        log::with_tail(
            self.frame.ports.app.epub,
            2,
            b"FBF",
            format_args!(
                "{} popup bands={}",
                if request.options.is_null() {
                    "Action"
                } else {
                    "Option"
                },
                self.frame.bands()
            ),
            &[],
        );
        Ok(())
    }
}

unsafe extern "C" fn visitor_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    let visitor = &mut *raw.cast::<Visitor<'_>>();
    let (Ok(first), Ok(count)) = (usize::try_from(first), usize::try_from(count)) else {
        return false;
    };
    let publish = !visitor.published.source.is_null();
    let painted = visitor
        .frame
        .read(visitor.published.receipt, publish, out, first, count);
    visitor.refused = painted.err();
    painted.is_ok()
}
unsafe extern "C" fn visitor_popup(raw: Raw, request: *const c_void) -> bool {
    let visitor = &mut *raw.cast::<Visitor<'_>>();
    let shown = visitor.popup(&*request.cast());
    visitor.refused = shown.err();
    shown.is_ok()
}

// The display calls this only between `install` and `detach`.
unsafe extern "C" fn feed(raw: Raw, dest: *mut u8, first: u16, rows: u16) -> u32 {
    let frame = &mut *raw.cast::<Frame>();
    if frame.feed(dest, first.into(), rows.into()) {
        return 0;
    }
    // The X4 owner closes a refused window itself.
    if frame.ports.target.width != 800 || !frame.ports.is(Query::IsUc8279) {
        freeink_x3_abandon_band();
    }
    1
}

unsafe extern "C" fn frozen_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let picture = &(*raw.cast::<Frozen>()).picture;
    let strip = picture.strip.0.as_ptr();
    let (Ok(first), Ok(count @ 1..=layers::ROWS)) =
        (usize::try_from(first), usize::try_from(count))
    else {
        return ptr::null();
    };
    if picture
        .stack
        .paint(panel(), strip, first, count, |plan, out, y, n| {
            replay_plan(&picture.target, plan, out, y, n)
        })
    {
        strip
    } else {
        ptr::null()
    }
}
unsafe extern "C" fn frozen_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Frozen>()));
}
unsafe extern "C" fn frozen_scratch(raw: Raw) -> *mut u8 {
    (*raw.cast::<Frozen>()).picture.strip.0.as_ptr()
}
unsafe extern "C" fn frozen_bytes(raw: Raw) -> usize {
    (*raw.cast::<Frozen>()).picture.stack.bytes()
}

static PREPARED: Operations = Operations {
    band: frozen_band,
    release: frozen_release,
    prepare: None,
    release_pixels: None,
    scratch: Some(frozen_scratch),
    bytes: Some(frozen_bytes),
    all_prepared: true,
};

/// Copy the live options of a receipt, so that the list can outlive its widgets.
pub(in crate::app) unsafe fn keep(receipt: Receipt) -> Result<Kept<options::Copy>, Refusal> {
    receipt.keep(|widget| options::Copy::of(widget))
}

/// Call this between the installation and the refresh. True means that a refresh of
/// `region` is enough. `previous` is `Receipt::outside` of the shown picture.
unsafe fn progress(
    frame: &Frame,
    receipt: &mut Receipt,
    region: xp_ui::scene::Rect,
    previous: u32,
) -> bool {
    let device = &frame.ports;
    // Only the X4 with a UC8279 refreshes a progress window.
    if device.target.width != 800 || !device.is(Query::IsUc8279) {
        return false;
    }
    let window = super::progress::Window::of(&device.target, region);
    super::progress::unchanged(frame, receipt, window, previous, || {
        freeink_x3_abandon_band()
    })
}
