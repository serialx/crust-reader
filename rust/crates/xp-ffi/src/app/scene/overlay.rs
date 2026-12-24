//! Popups above the shown screen.
//!
//! There are two ways to draw one, and both end the deep route of the screen below before a label
//! is recorded:
//! - `show` makes a layer. It copies the rows of the screen below and can outlive its activity.
//! - `above` adds the popup to a live source. A native list gives its checked frame away for it
//!   (`Step::Take`). The viewer, a book page and the Rust list keep their frame, because it ends
//!   with their route. They get the request while their rows are lent.
//!
//! The caller holds the render lock.
extern crate alloc;
use super::{
    kept::{self, Head, Kept},
    list::{layers, record, target, xp_native_source_publish, Operations as Detach, Use},
};
use crate::{
    app::{
        epub::{
            band_geometry::BandGeometry,
            display::{Physical, Query},
            option_popup::layer::ui_font,
        },
        popup,
        presentation_source::{xp_native_sleep_displayed, Rows, Source},
        stable_owner::allocate,
        text_paint::XP_APP_TEXT_FACTS,
        App,
    },
    display_source::DisplaySource,
    font_registry::Owner,
    ui_plan::{self, Plan},
};
use alloc::boxed::Box;
use core::{
    alloc::Layout,
    ffi::{c_void, CStr},
    mem::{self, align_of, size_of, ManuallyDrop},
    ptr::{self, NonNull},
};
use xp_core::glyph::{Clip, GlyphTarget};

type Raw = *mut c_void;
const NO_BAR: i16 = layers::NO_BAR;
const ROWS: usize = 80;

extern "C" {
    /// ListBandPresentation.cpp. `Popup` and `Lend` always drop the frame.
    fn xp_native_list_frame(step: Step, object: Raw, visit: Use, context: Raw) -> bool;
    fn freeink_x3_abandon_band();
    fn xp_native_screen_replace_pending(source: *mut DisplaySource) -> bool;
}

/// XpListFrame in PresentationSource.h.
#[repr(u32)]
enum Step {
    /// The object is the lent rows. Only a live native list agrees, and `Rows::owner` is then ours.
    Take,
    /// The object is a taken frame, the context is the request.
    Popup,
    /// The object is a taken frame.
    Lend,
    /// The object is the detached rows of a source that got `Parent::defer`.
    Finish,
}

/// Why a popup is not on the panel. A person sees no message, so the log has to tell.
type Refused = &'static [u8];
const NO_LABEL: Refused = b"Popup refused: no memory for its label";
const NO_ROWS: Refused = b"Popup refused: no memory, or the screen below gave no rows";
const NO_PANEL: Refused = b"Popup refused: the panel did not take it";
const NO_SOURCE: Refused = b"Popup refused by the screen below";

/// PopupRequest in PresentationSource.h.
#[repr(C)]
pub(in crate::app) struct Request {
    pub(in crate::app) message: *const u8,
    pub(in crate::app) bounds: *const [i32; 4],
    pub(in crate::app) progress: i32,
    pub(in crate::app) refresh: unsafe extern "C" fn(Raw),
    pub(in crate::app) options: *const c_void,
}

/// DetachedRows in PresentationSource.h.
#[repr(C)]
struct Parent {
    changed: bool,
    sleep: bool,
    /// A native list may leave its popups out. `Step::Finish` adds them.
    defer: bool,
    owner: Raw,
    operations: *const Detach,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Parent>() == 12 && size_of::<Request>() == 20);
impl Parent {
    unsafe fn ops(&self) -> Option<&'static Detach> {
        self.operations.as_ref()
    }
    unsafe fn reset(&mut self) {
        if let Some(ops) = self.ops() {
            (ops.release)(self.owner)
        }
        self.owner = ptr::null_mut();
        self.operations = ptr::null();
    }
}
impl Drop for Parent {
    fn drop(&mut self) {
        unsafe { self.reset() }
    }
}

/// A label, or a bar whose label is gone. The layer has a copy of each bar and of each label in RAM.
#[derive(Clone, Copy)]
struct Item {
    /// The text, or the four numbers of the bar.
    data: *const u8,
    value: i16,
    bar: bool,
}
impl Item {
    /// The bytes to copy.
    unsafe fn copied(&self) -> usize {
        if self.bar {
            size_of::<[i32; 4]>()
        } else if (XP_APP_TEXT_FACTS.flash)(self.data) {
            0
        } else {
            CStr::from_ptr(self.data.cast()).to_bytes_with_nul().len()
        }
    }
}

/// A block for items or for pixels.
struct Bytes(NonNull<u8>, usize);
impl Bytes {
    fn layout(len: usize) -> Layout {
        unsafe { Layout::from_size_align_unchecked(len, align_of::<Item>()) }
    }
    fn new(len: usize) -> Option<Self> {
        NonNull::new(unsafe { alloc::alloc::alloc(Self::layout(len)) }).map(|p| Self(p, len))
    }
}
impl Drop for Bytes {
    fn drop(&mut self) {
        unsafe { alloc::alloc::dealloc(self.0.as_ptr(), Self::layout(self.1)) }
    }
}

pub(in crate::app) struct Layer {
    orientation: u8,
    white: bool,
    clear: bool,
    count: u8,
    /// Of the last request.
    bounds: [i16; 4],
    items: Option<Bytes>,
}
static LAYER: kept::Operations = kept::Operations {
    rows: xp_popup_layer_rows,
    destroy: xp_popup_layer_destroy,
};

impl Layer {
    fn items(&self) -> &[Item] {
        match &self.items {
            Some(p) => unsafe {
                core::slice::from_raw_parts(p.0.as_ptr().cast(), self.count.into())
            },
            None => &[],
        }
    }

    /// Take over the labels below and add the request. Every text gets its own copy.
    #[inline(never)]
    unsafe fn fill(&mut self, app: &App, old: Option<&Layer>, request: &Request) -> Option<()> {
        let new = *request.bounds;
        self.bounds = new.map(|v| v as i16);
        let below = old.map_or(&[][..], Layer::items);
        let mut keep = below.len();
        let bar = request.message.is_null();
        if !bar {
            // A centered box covers a box of the same height that is not wider.
            while let Some(last) = keep.checked_sub(1).map(|i| &below[i]) {
                if last.bar {
                    break;
                }
                let b = bounds(app, last.data);
                if b[1] != new[1] || b[3] != new[3] || b[2] > new[2] {
                    break;
                }
                keep -= 1;
            }
        }
        let update = bar && keep != 0 && old.is_some_and(|o| o.bounds == self.bounds);
        let add = (!update).then(|| Item {
            data: if bar {
                request.bounds.cast()
            } else {
                request.message
            },
            value: NO_BAR,
            bar,
        });
        let every = || below[..keep].iter().copied().chain(add);
        // One block has the items and then their copies. The next bar stays aligned.
        let bytes = every()
            .map(|item| size_of::<Item>() + item.copied().next_multiple_of(4))
            .sum();
        let store = Bytes::new(bytes)?;
        let items = store.0.as_ptr().cast::<Item>();
        self.count = every().count() as u8;
        let mut at = items.add(self.count.into()).cast::<u8>();
        for (i, mut item) in every().enumerate() {
            let n = item.copied();
            if n != 0 {
                ptr::copy_nonoverlapping(item.data, at, n);
                item.data = at;
                at = at.add(n.next_multiple_of(4));
            }
            items.add(i).write(item);
        }
        if bar {
            (*items.add(usize::from(self.count) - 1)).value = request.progress as i16;
        }
        self.items = Some(store);
        Some(())
    }
}

#[inline(never)]
pub(in crate::app) unsafe fn bounds(app: &App, text: *const u8) -> [i32; 4] {
    let mut facts = popup::Facts::default();
    (app.resources.popup_facts)(&mut facts);
    let b = popup::label_bounds(&facts, CStr::from_ptr(text.cast()).to_bytes());
    [b.x, b.y, b.w, b.h]
}

/// The recorded labels and the rows below them.
struct Snapshot {
    layer: Kept<Layer>,
    parent: Parent,
    plan: Option<Box<Plan>>,
    /// Ours if `owned`, else the band of the screen below.
    strip: *mut u8,
    generation: u32,
    /// Of the target of the plan. The other fields are the same for every band.
    clip: [i16; 4],
    turned: u8,
    absolute: u8,
    first: bool,
    reuse: bool,
    inverted: bool,
    owned: bool,
}
impl Drop for Snapshot {
    fn drop(&mut self) {
        self.drop_strip()
    }
}

impl Snapshot {
    fn drop_strip(&mut self) {
        let strip = mem::replace(&mut self.strip, ptr::null_mut());
        if let (true, Some(p)) = (mem::take(&mut self.owned), NonNull::new(strip)) {
            drop(Bytes(p, BandGeometry::current().stride * ROWS));
        }
    }

    unsafe fn prepare(&mut self) -> bool {
        if self.plan.is_some() {
            return true;
        }
        if let Some(ready) = self.parent.ops().and_then(|ops| ops.prepare) {
            if !ready(self.parent.owner) {
                self.parent.reset();
                return false;
            }
        }
        self.record().is_some()
    }

    #[inline(never)]
    unsafe fn record(&mut self) -> Option<()> {
        let app = crate::app::app()?;
        let layer = &*self.layer.get_mut();
        let used = 16
            + self
                .parent
                .ops()
                .and_then(|ops| ops.bytes)
                .map_or(0, |bytes| bytes(self.parent.owner));
        let budget = layers::BUDGET.checked_sub(used).filter(|n| *n != 0)?;
        let before = orientation();
        (app.epub.render_orientation)(layer.orientation);
        let plan = self.labels(app, layer, budget);
        (app.epub.render_orientation)(before);
        self.plan = Some(plan?);
        Some(())
    }

    #[inline(never)]
    unsafe fn labels(&mut self, app: &App, layer: &Layer, budget: usize) -> Option<Box<Plan>> {
        let page = target();
        let g = BandGeometry::current();
        let t = &page.glyphs;
        if t.width as usize != g.width
            || t.height as usize != g.height
            || t.stride as usize != g.stride
            || t.strip != 0
            || t.scanning != 0
            || t.plane != 0
        {
            return None;
        }
        self.inverted = app.epub.query(Query::Inverted) != 0;
        self.generation = record::generation(page.fonts);
        if !self.owned {
            self.strip = match self.parent.ops().and_then(|ops| ops.scratch) {
                Some(scratch) if self.reuse => scratch(self.parent.owner),
                _ => ptr::null_mut(),
            };
            if self.strip.is_null() {
                self.strip = ManuallyDrop::new(Bytes::new(g.stride * ROWS)?).0.as_ptr();
                self.owned = true;
            }
        }
        let mut partial = false;
        let plan = record::popup(
            &page,
            budget,
            &record::Below {
                font: ui_font(),
                keep_list: false,
                header: None,
            },
            &mut self.generation,
            &mut partial,
            |message| super::list::log_failure(message),
            &mut |plan| draw(app, layer.items(), plan),
        )
        .ok()?;
        let c = &page.glyphs.clip;
        self.clip = [c.left, c.top, c.right, c.bottom].map(|v| v as i16);
        self.turned = page.glyphs.orientation;
        self.absolute = page.glyphs.absolute;
        Some(plan)
    }

    unsafe fn paint(&self, out: *mut u8, first: usize, rows: usize) -> bool {
        let g = BandGeometry::current();
        if out.is_null() || rows == 0 || first + rows > g.height {
            return false;
        }
        let bytes = rows * g.stride;
        if let Some(ops) = self.parent.ops() {
            let below = (ops.band)(self.parent.owner, first as i32, rows as i32);
            if below.is_null() {
                return false;
            }
            if below != out.cast_const() {
                ptr::copy_nonoverlapping(below, out, bytes);
            }
        } else {
            ptr::write_bytes(out, 0xff, bytes);
        }
        self.replay(out, first, rows)
    }

    // The rows of a page are the deeper call. Keep this target off their stack.
    #[inline(never)]
    unsafe fn replay(&self, out: *mut u8, first: usize, rows: usize) -> bool {
        let g = BandGeometry::current();
        let [left, top, right, bottom] = self.clip.map(i32::from);
        let band = GlyphTarget {
            buffer: out,
            buffer_len: (rows * g.stride) as u32,
            width: g.width as i32,
            height: g.height as i32,
            stride: g.stride as i32,
            origin_y: first as i32,
            rows: rows as i32,
            clip: Clip {
                left,
                top,
                right,
                bottom,
            },
            orientation: self.turned,
            plane: 0,
            absolute: self.absolute,
            strip: 1,
            scanning: 0,
        };
        self.plan
            .as_ref()
            .is_some_and(|plan| ui_plan::xp_ui_plan_replay(plan, &band))
    }

    #[inline(never)]
    unsafe fn send(&mut self, request: &Request) -> bool {
        let Some(app) = crate::app::app() else {
            return false;
        };
        let g = BandGeometry::current();
        let stable = |s: &Self| {
            s.inverted == (app.epub.query(Query::Inverted) != 0)
                && record::generation(fonts()) == s.generation
        };
        if !self.paint(self.strip, g.first(), g.first_rows()) || !stable(self) {
            return false;
        }
        self.first = true;
        let mut source = DisplaySource {
            struct_size: size_of::<DisplaySource>() as u32,
            ctx: ptr::from_mut(self).cast(),
            scratch: self.strip,
            capacity: (g.stride * ROWS) as u32,
            rows: ROWS as u16,
            width: g.width as u16,
            paint: Some(xp_popup_layer_feed),
        };
        if !xp_native_screen_replace_pending(&mut source) {
            return false;
        }
        let ready = stable(self);
        if ready {
            (request.refresh)(renderer());
            xp_native_source_publish(self.layer.source());
        }
        app.epub.source(ptr::null_mut());
        ready
    }
}

#[inline(never)]
unsafe fn draw(app: &App, items: &[Item], plan: &mut Plan) {
    for item in items {
        if item.bar {
            popup::record_bar(app, *item.data.cast(), item.value, plan);
        } else {
            popup::label(app, item.data, item.value, plan);
        }
    }
}

/// Copy the rows of the screen below, then record the labels.
#[inline(never)]
unsafe fn capture(
    layer: &Kept<Layer>,
    repeat: bool,
    changed: bool,
    sleep: bool,
    immediate: bool,
    white: bool,
) -> Option<Box<Snapshot>> {
    let plain = layer
        .get()
        .items()
        .iter()
        .all(|i| !i.bar && i.value == NO_BAR);
    let mut snap = allocate(|p: *mut Snapshot| {
        p.write(Snapshot {
            layer: layer.clone(),
            parent: Parent {
                changed,
                sleep,
                defer: !repeat && !sleep,
                owner: ptr::null_mut(),
                operations: ptr::null(),
            },
            plan: None,
            strip: ptr::null_mut(),
            generation: 0,
            clip: [0; 4],
            turned: 0,
            absolute: 0,
            first: false,
            reuse: (sleep || immediate) && plain,
            inverted: false,
            owned: false,
        });
    })?;
    let root = layer.root().cast::<Source>();
    if !layer.get().white
        && !root.is_null()
        && !(((*root).replay)(
            (*root).owner,
            None,
            ptr::null_mut(),
            ptr::from_mut(&mut snap.parent).cast(),
            repeat,
        ) && (!snap.parent.defer
            || xp_native_list_frame(
                Step::Finish,
                ptr::from_mut(&mut snap.parent).cast(),
                None,
                ptr::null_mut(),
            )))
    {
        if !white {
            return None;
        }
        layer.replace_root(ptr::null());
        snap.parent.reset();
    }
    snap.prepare().then_some(snap)
}

/// The popup that the panel shows, if it is a layer.
unsafe fn current() -> Option<*mut Head> {
    kept::overlay(xp_native_sleep_displayed().cast())
}

/// Take over the shown labels and the request. This returns before the screen below is asked for its rows.
#[inline(never)]
unsafe fn begin(app: &App, request: &Request) -> Option<Kept<Layer>> {
    let old = current().map(|head| kept::value::<Layer>(head));
    let root = kept::root_of(xp_native_sleep_displayed().cast());
    let layer = Kept::allocate(&LAYER, || Layer {
        orientation: orientation(),
        white: old.is_some_and(|o| o.clear || o.white),
        clear: false,
        count: 0,
        bounds: [0; 4],
        items: None,
    })?;
    layer.replace_root(root);
    (*layer.get_mut()).fill(app, old.filter(|o| !o.clear), request)?;
    Some(layer)
}
#[inline(never)]
unsafe fn orientation() -> u8 {
    target().glyphs.orientation
}
#[inline(never)]
unsafe fn renderer() -> Raw {
    target().native
}
#[inline(never)]
unsafe fn fonts() -> *const Owner {
    target().fonts
}

/// A refusal keeps the last picture.
#[inline(never)]
unsafe fn show(app: &App, request: &Request) -> Result<(), Refused> {
    let layer = begin(app, request).ok_or(NO_LABEL)?;
    let outgoing = kept::owned(layer.root());
    let mut snap = capture(&layer, false, false, false, true, !outgoing);
    if snap.is_none() && outgoing {
        app.epub.font_release(app.resources.font_owner);
        snap = capture(&layer, false, false, false, true, true);
    }
    if snap.ok_or(NO_ROWS)?.send(request) {
        Ok(())
    } else {
        Err(NO_PANEL)
    }
}

/// The next popup starts on white, because the screen below was cleared.
pub(in crate::app) unsafe fn clear_canvas() {
    if let Some(head) = current() {
        (*kept::value_mut::<Layer>(head)).clear = true;
    }
}

#[no_mangle]
unsafe extern "C" fn xp_popup_layer_feed(raw: Raw, out: *mut u8, first: u16, rows: u16) -> u32 {
    let snap = &mut *raw.cast::<Snapshot>();
    let g = BandGeometry::current();
    let (y, n) = (usize::from(first), usize::from(rows));
    if out != snap.strip
        || !(1..=ROWS).contains(&n)
        || y + n > g.height
        || (if snap.first {
            y != g.first() || n != g.first_rows()
        } else {
            !snap.paint(out, y, n)
        })
    {
        // The X4 owner closes a refused window itself.
        if g.width != 800
            || crate::app::app().is_none_or(|app| app.epub.query(Query::IsUc8279) == 0)
        {
            freeink_x3_abandon_band();
        }
        return 1;
    }
    snap.first = false;
    if snap.inverted {
        layers::invert(out, n * g.stride);
    }
    0
}

#[no_mangle]
unsafe extern "C" fn xp_popup_layer_band(raw: Raw, first: i32, rows: i32) -> *const u8 {
    let snap = &*raw.cast::<Snapshot>();
    let strip = snap.strip;
    if first >= 0
        && rows > 0
        && snap.plan.is_some()
        && snap.paint(strip, first as usize, rows as usize)
    {
        strip
    } else {
        ptr::null()
    }
}
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Snapshot>()))
}
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_prepare(raw: Raw) -> bool {
    (*raw.cast::<Snapshot>()).prepare()
}
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_release_pixels(raw: Raw) {
    let snap = &mut *raw.cast::<Snapshot>();
    snap.plan = None;
    snap.drop_strip();
    if let Some(release) = snap.parent.ops().and_then(|ops| ops.release_pixels) {
        release(snap.parent.owner)
    }
}
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_scratch(raw: Raw) -> *mut u8 {
    (*raw.cast::<Snapshot>()).strip
}
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_bytes(raw: Raw) -> usize {
    let snap = &*raw.cast::<Snapshot>();
    let below = snap.parent.ops().and_then(|ops| ops.bytes);
    snap.plan.as_ref().map_or(0, |plan| {
        ui_plan::xp_ui_plan_bytes(plan) + 16 + below.map_or(0, |bytes| bytes(snap.parent.owner))
    })
}
static ONCE: Detach = Detach {
    band: xp_popup_layer_band,
    release: xp_popup_layer_release,
    prepare: None,
    release_pixels: None,
    scratch: Some(xp_popup_layer_scratch),
    bytes: Some(xp_popup_layer_bytes),
    all_prepared: false,
};
static TWICE: Detach = Detach {
    prepare: Some(xp_popup_layer_prepare),
    release_pixels: Some(xp_popup_layer_release_pixels),
    ..ONCE
};

#[no_mangle]
unsafe extern "C" fn xp_popup_layer_paint(raw: Raw, out: *mut u8, first: i32, rows: i32) -> bool {
    let snap = &*raw.cast::<Snapshot>();
    first >= 0 && rows > 0 && snap.paint(out, first as usize, rows as usize)
}

/// Lend the layer with the rows below it, or give them to `out`.
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let layer = Kept::<Layer>::retain(head);
    let (changed, sleep) = out
        .cast::<Parent>()
        .as_ref()
        .map_or((false, false), |p| (p.changed, p.sleep));
    let Some(mut snap) = capture(&layer, repeat, changed, sleep, false, false) else {
        return false;
    };
    if let Some(visit) = visit {
        let scratch = snap.strip;
        let mut rows = Rows {
            owner: ptr::from_mut(&mut *snap).cast(),
            paint: xp_popup_layer_paint,
            popup: None,
            scratch,
        };
        visit(context, &mut rows);
        return true;
    }
    let reusable = repeat
        && snap
            .parent
            .ops()
            .is_none_or(|ops| ops.release_pixels.is_some());
    super::list::xp_native_splash_adopt(
        out,
        Box::into_raw(snap).cast(),
        if reusable { &TWICE } else { &ONCE },
    );
    true
}
#[no_mangle]
unsafe extern "C" fn xp_popup_layer_destroy(head: *mut Head) {
    kept::destroy::<Layer>(head)
}

/// ListBandPresentation::Popup.
#[repr(C)]
struct Entry {
    data: *const c_void,
    value: i16,
    kind: u8,
}
/// How a native list records one popup.
#[repr(C)]
struct Recording {
    entry: *const Entry,
    budget: u32,
    generation: *mut u32,
    underlay: u8,
    list: bool,
}

/// Record one popup above a native list. Null means that the plan or a font was refused.
#[no_mangle]
unsafe extern "C" fn xp_popup_record(request: *const Recording) -> *mut Plan {
    let request = &*request;
    let entry = &*request.entry;
    let Some(app) = crate::app::app() else {
        return ptr::null_mut();
    };
    const STATUS: u8 = 1;
    const BOOKMARKS: u8 = 2;
    const SETTINGS: u8 = 3;
    const OPTIONS: u8 = 3;
    let header = if request.underlay == STATUS {
        c"0123456789%: APM"
    } else {
        c"0"
    };
    let page = target();
    let mut partial = false;
    record::popup(
        &page,
        request.budget as usize,
        &record::Below {
            font: ui_font(),
            keep_list: request.underlay == BOOKMARKS
                || request.underlay == SETTINGS && entry.kind == OPTIONS,
            header: request.list.then_some(header),
        },
        &mut *request.generation,
        &mut partial,
        |message| super::list::log_failure(message),
        &mut |plan| above_list(app, entry, plan),
    )
    .map_or(ptr::null_mut(), Box::into_raw)
}

#[inline(never)]
unsafe fn above_list(app: &App, entry: &Entry, plan: &mut Plan) {
    use crate::app::epub::option_popup::layer;
    match entry.kind {
        1 => popup::label(app, entry.data.cast(), entry.value, plan),
        2 => popup::record_bar(app, *entry.data.cast(), entry.value, plan),
        3 => layer::live(app.resources, plan, entry.data, entry.value.into()),
        // The page below a reader dialog has its own hints.
        4 => layer::reader(app.resources, plan, entry.data, entry.value.into()),
        5 | 6 => layer::saved(
            app.resources,
            plan,
            entry.data,
            entry.value.into(),
            entry.kind == 5,
        ),
        _ => {}
    }
}

/// How a live source answered a popup.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Answer {
    Drawn,
    /// Its rows have no popup support.
    Unsupported,
    /// It gave no rows, or it refused the popup.
    Refused,
}

/// One popup for the rows of a live source.
struct Above<'a> {
    request: &'a Request,
    frame: Raw,
    answer: Answer,
}
/// Take the frame of a live list, so that its deep route returns before the popup is recorded.
/// Every other source gets the request while its rows are lent.
#[inline(never)]
unsafe fn ask(source: *const Source, request: &Request) -> (Raw, Answer) {
    let mut above = Above {
        request,
        frame: ptr::null_mut(),
        answer: Answer::Refused,
    };
    ((*source).replay)(
        (*source).owner,
        Some(xp_popup_visit),
        ptr::from_mut(&mut above).cast(),
        ptr::null_mut(),
        false,
    );
    (above.frame, above.answer)
}
#[no_mangle]
unsafe extern "C" fn xp_popup_visit(context: Raw, rows: *mut Rows) {
    let above = &mut *context.cast::<Above<'_>>();
    above.frame = taken(rows);
    if !above.frame.is_null() {
        return;
    }
    above.answer = match (*rows).popup {
        None => Answer::Unsupported,
        Some(popup) if popup((*rows).owner, ptr::from_ref(above.request).cast()) => Answer::Drawn,
        Some(_) => Answer::Refused,
    };
}
/// The frame of a live native list, or null for every other source.
#[inline(always)]
unsafe fn taken(rows: *mut Rows) -> Raw {
    if xp_native_list_frame(Step::Take, rows.cast(), None, ptr::null_mut()) {
        (*rows).owner
    } else {
        ptr::null_mut()
    }
}

/// Send one popup above a live source.
pub(in crate::app) unsafe fn above(source: *const Source, request: &Request) -> Answer {
    let (frame, answer) = ask(source, request);
    if frame.is_null() {
        return answer;
    }
    let request = ptr::from_ref(request).cast_mut().cast();
    if xp_native_list_frame(Step::Popup, frame, None, request) {
        Answer::Drawn
    } else {
        Answer::Refused
    }
}

struct Loan {
    visit: Use,
    context: Raw,
    frame: Raw,
}
/// Lend the rows of a source. The rows of a live list are lent after its deep route has returned.
#[inline(never)]
pub(in crate::app) unsafe fn visit(source: *const Source, visit: Use, context: Raw) {
    let mut loan = Loan {
        visit,
        context,
        frame: ptr::null_mut(),
    };
    ((*source).replay)(
        (*source).owner,
        Some(xp_popup_loan_visit),
        ptr::from_mut(&mut loan).cast(),
        ptr::null_mut(),
        false,
    );
    if !loan.frame.is_null() {
        xp_native_list_frame(Step::Lend, loan.frame, visit, context);
    }
}
#[no_mangle]
unsafe extern "C" fn xp_popup_loan_visit(context: Raw, rows: *mut Rows) {
    let loan = &mut *context.cast::<Loan>();
    loan.frame = taken(rows);
    if loan.frame.is_null() {
        if let Some(visit) = loan.visit {
            visit(loan.context, rows)
        }
    }
}

/// Draw a label or a bar. The only entry for the popups of both languages.
///
/// A `provided` source is the only place of the popup. `canvas` always copies the shown screen,
/// under the lock of the caller. False keeps the last picture.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_popup_submit(
    request: *const Request,
    provided: *const Source,
    canvas: bool,
) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    let mut token = ptr::null_mut();
    if !canvas && (app.runtime.render_owned_by_current_task_retire_p18)() == 0 {
        token = (app.runtime.render_try_lock)();
        if token.is_null() {
            return false;
        }
    }
    let drawn = submit(app, &*request, provided, canvas);
    if !token.is_null() {
        (app.runtime.render_unlock)(token);
    }
    if let Err(reason) = drawn {
        super::list::log_failure(reason);
    }
    drawn.is_ok()
}

#[inline(always)]
unsafe fn submit(
    app: &App,
    request: &Request,
    provided: *const Source,
    canvas: bool,
) -> Result<(), Refused> {
    if !provided.is_null() {
        return match above(provided, request) {
            Answer::Drawn => Ok(()),
            _ => Err(NO_SOURCE),
        };
    }
    if !canvas {
        let shown = xp_native_sleep_displayed();
        // A live list keeps only the address of a label. A label in memory needs a copy.
        let lasting = request.message.is_null() || (XP_APP_TEXT_FACTS.flash)(request.message);
        if !shown.is_null()
            && lasting
            && !kept::owned(shown.cast())
            && above(shown, request) == Answer::Drawn
        {
            return Ok(());
        }
    }
    show(app, request)
}
