//! Popups above the shown screen.
//!
//! There are two ways to draw one, and both end the deep route of the screen below before a label
//! is recorded:
//! - `show` makes a layer. It copies the rows of the screen below and can outlive its activity.
//! - `above` adds the popup to a live source. The viewer, a book page and the Rust list get the
//!   request while their rows are lent, because their frame ends with their route.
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
    fn freeink_x3_abandon_band();
    fn xp_native_screen_replace_pending(source: *mut DisplaySource) -> bool;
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
    chapter: bool,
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
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = {
    assert!(size_of::<Item>() == 8);
    assert!(size_of::<Head>() + size_of::<Layer>() == 44);
};
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
const _: () = {
    // Bytes uses the native size and alignment of Item. Copied bars follow the array.
    assert!(align_of::<Item>() >= align_of::<i32>());
    assert!(size_of::<Item>().is_multiple_of(align_of::<i32>()));
};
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
    unsafe fn fill(
        &mut self,
        app: &App,
        old: Option<&Layer>,
        request: &Request,
        chapter: bool,
    ) -> Option<()> {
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
            chapter,
        });
        let copied = |item: &Item| {
            if item.bar {
                size_of::<[i32; 4]>()
            } else if (XP_APP_TEXT_FACTS.flash)(item.data) {
                0
            } else {
                CStr::from_ptr(item.data.cast()).to_bytes_with_nul().len()
            }
        };
        let every = || below[..keep].iter().copied().chain(add);
        // One block has the items and then their copies. The next bar stays aligned.
        let bytes = every()
            .map(|item| size_of::<Item>() + copied(&item).next_multiple_of(4))
            .sum();
        let store = Bytes::new(bytes)?;
        let items = store.0.as_ptr().cast::<Item>();
        self.count = every().count() as u8;
        let mut at = items.add(self.count.into()).cast::<u8>();
        for (i, mut item) in every().enumerate() {
            let n = copied(&item);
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
            if item.chapter {
                chapter_back(app, plan);
            }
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
        ) && (repeat || sleep || !snap.parent.operations.is_null()))
    {
        if !white {
            return None;
        }
        layer.replace_root(ptr::null());
        snap.parent.reset();
    }
    snap.prepare().then_some(snap)
}

// Keep the recording scratch off the stack of plain labels and progress bars.
#[inline(never)]
unsafe fn chapter_back(app: &App, plan: &mut Plan) {
    use crate::app::{abi::Text, hints::Recording};
    let mut facts = popup::Facts::default();
    (app.resources.popup_facts)(&mut facts);
    let mut slot = mem::MaybeUninit::uninit();
    let footer = Recording::sample(&mut slot, facts.layout.screen, || {
        let empty = Text::from_bytes(b"");
        [
            app.resources.translate(xp_core::i18n::ids::STR_BACK),
            empty,
            empty,
            empty,
        ]
    });
    footer.paint(app.resources, ptr::from_mut(plan).cast());
}

/// The reader holds the render lock and has cleared the previous presentation.
#[cfg(feature = "band-only")]
pub(in crate::app) unsafe fn chapter_error(app: &App, label: u16) {
    let message = app.resources.translate(label).data;
    let request = Request {
        message,
        bounds: &bounds(app, message),
        progress: 0,
        refresh: popup::fast,
        options: ptr::null(),
    };
    if let Err(reason) = show(app, &request, true) {
        super::list::log_failure(reason);
    }
}

/// Take over the shown labels and the request. This returns before the screen below is asked for its rows.
#[inline(never)]
unsafe fn begin(app: &App, request: &Request, chapter: bool) -> Option<Kept<Layer>> {
    let shown = xp_native_sleep_displayed().cast();
    let old = kept::overlay(shown).map(|head| kept::value::<Layer>(head));
    let root = kept::root_of(shown);
    let layer = Kept::allocate(&LAYER, || Layer {
        orientation: orientation(),
        white: old.is_some_and(|o| o.clear || o.white),
        clear: false,
        count: 0,
        bounds: [0; 4],
        items: None,
    })?;
    layer.replace_root(root);
    (*layer.get_mut()).fill(app, old.filter(|o| !o.clear), request, chapter)?;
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
unsafe fn show(app: &App, request: &Request, chapter: bool) -> Result<(), Refused> {
    let layer = begin(app, request, chapter).ok_or(NO_LABEL)?;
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
    if let Some(head) = kept::overlay(xp_native_sleep_displayed().cast()) {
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
    answer: Answer,
}
#[no_mangle]
unsafe extern "C" fn xp_popup_visit(context: Raw, rows: *mut Rows) {
    let above = &mut *context.cast::<Above<'_>>();
    above.answer = match (*rows).popup {
        None => Answer::Unsupported,
        Some(popup) if popup((*rows).owner, ptr::from_ref(above.request).cast()) => Answer::Drawn,
        Some(_) => Answer::Refused,
    };
}

/// Send one popup above a live source. It gets the request while its rows are lent.
#[inline(never)]
pub(in crate::app) unsafe fn above(source: *const Source, request: &Request) -> Answer {
    let mut above = Above {
        request,
        answer: Answer::Refused,
    };
    ((*source).replay)(
        (*source).owner,
        Some(xp_popup_visit),
        ptr::from_mut(&mut above).cast(),
        ptr::null_mut(),
        false,
    );
    above.answer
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
        // A live source keeps only the address of a label. A label in memory needs a copy.
        let lasting = request.message.is_null() || (XP_APP_TEXT_FACTS.flash)(request.message);
        if !shown.is_null()
            && lasting
            && !kept::owned(shown.cast())
            && above(shown, request) == Answer::Drawn
        {
            return Ok(());
        }
    }
    show(app, request, false)
}
