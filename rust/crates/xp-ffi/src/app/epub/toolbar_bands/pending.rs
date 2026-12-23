//! A toolbar update on its way to the panel, and after it until the baseline is written.
//!
//! The render lock covers every access. The panel feed runs inside the refresh that the lock
//! holder started.
use super::{
    direct::{self, replay_over, Layers},
    list, publish_source, recipe, xp_native_recorded_source, Prepare, Raw,
};
use crate::{
    app::{
        self,
        column_damage::{xp_app_column_damage, History, Window},
        epub::{
            abi::XpEpubLeaves,
            band_geometry::BandGeometry,
            book_owner::log,
            option_popup::dialog,
            render::{
                pages::{OpenPage, Strip, ROWS},
                xp_epub_release_page,
            },
            render_resources::{
                physical::{Physical, Query},
                renderer::FrozenPage,
            },
            EpubSession,
        },
        scene::list::{Rows, Use},
        stable_owner::allocate,
    },
    display_source::{DisplayHomeSource, DisplaySource},
};
use alloc::boxed::Box;
use core::{
    ffi::c_void,
    mem::{ManuallyDrop, MaybeUninit},
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};
use xp_core::glyph::GlyphTarget;

extern crate alloc;
extern "C" {
    fn freeink_x3_abandon_band();
    /// The update whose rows the panel still needs, or null. Another screen may own it.
    fn xp_native_pending_baseline() -> *mut Baseline;
}

/// The SDK's DeferredBaseline. The panel calls `release` once, when it no longer needs the rows.
#[repr(C)]
pub(super) struct Baseline {
    release: unsafe extern "C" fn(*mut Baseline),
    transfer: *mut c_void,
}

/// The direct toolbar: the page, one plan above it and the strip that the panel reads.
struct Direct {
    layers: Box<Layers>,
    strip: Strip,
    target: GlyphTarget,
    generation: u32,
    calls: u32,
    inverted: bool,
    installed: bool,
    source: DisplayHomeSource,
}

const BODY: usize = 248;
union Body {
    /// ListBandPresentation, built and dropped by RustEpubResources.cpp.
    list: MaybeUninit<[u32; BODY / 4]>,
    direct: ManuallyDrop<Direct>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Empty,
    Direct,
    List,
}

#[repr(C)]
struct Update {
    body: Body,
    baseline: Baseline,
    page: *mut FrozenPage,
    open: ManuallyDrop<OpenPage>,
    references: u32,
    /// The receipt that this update put on the panel.
    source: *const recipe::Source,
    kind: Kind,
    deferred: bool,
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    // One heap block of the former native size, so fixed heap marks do not move.
    assert!(size_of::<Update>() == super::UPDATE && size_of::<Direct>() <= BODY);
    assert!(core::mem::offset_of!(Update, baseline) == BODY && align_of::<Update>() == 4);
};

unsafe fn generation() -> u32 {
    let fonts = app::app().unwrap().resources.font_owner.get();
    (*(*fonts.cast::<crate::font_registry::Owner>())
        .registry
        .generation)
        .load(Ordering::Acquire)
}
fn leaves() -> &'static XpEpubLeaves {
    app::app().unwrap().epub
}
unsafe fn inverted() -> bool {
    leaves().query(Query::Inverted) != 0
}

impl Direct {
    /// Reserve the strip after the plan, so a refused plan costs nothing more.
    #[inline(never)]
    unsafe fn new(layers: Box<Layers>) -> Option<Self> {
        let page = direct::target();
        if !direct::panel(&page.glyphs) {
            return None;
        }
        let (inverted, generation) = (inverted(), generation());
        let strip = Strip::new()?;
        let g = BandGeometry::current();
        let scratch = strip.pixels();
        Some(Self {
            layers,
            strip,
            target: page.glyphs,
            generation,
            calls: 0,
            inverted,
            installed: false,
            source: DisplayHomeSource {
                source: DisplaySource {
                    struct_size: size_of::<DisplaySource>() as u32,
                    ctx: ptr::null_mut(),
                    scratch,
                    capacity: (g.stride * ROWS) as u32,
                    rows: ROWS as u16,
                    width: g.width as u16,
                    paint: Some(xp_toolbar_feed),
                },
                previous: 0,
                current: 0,
                first: 0,
                end: 0,
            },
        })
    }

    unsafe fn paint(&self, out: *mut u8, first: i32, count: i32) -> bool {
        let height = self.target.height;
        if out.is_null() || first < 0 || count <= 0 || count > height || first > height - count {
            return false;
        }
        (*self.layers.page).paint(out, first as u16, count as u16)
            && self
                .layers
                .overlay
                .as_ref()
                .is_some_and(|plan| replay_over(plan, &self.target, out, first, count))
    }

    /// Lend the strip to the panel, with its first band ready. `this` must not move again.
    #[inline(never)]
    unsafe fn install(this: *mut Self) -> bool {
        let frame = &mut *this;
        if frame.inverted != inverted() || frame.generation != generation() {
            return false;
        }
        frame.source.source.ctx = this.cast();
        let leaves = leaves();
        frame.installed = leaves.source(ptr::addr_of_mut!((*this).source.source));
        if !frame.installed {
            return false;
        }
        if frame.generation != generation() {
            leaves.source(ptr::null_mut());
            frame.installed = false;
            return false;
        }
        let g = BandGeometry::current();
        frame.paint(
            frame.strip.pixels(),
            g.first() as i32,
            g.first_rows() as i32,
        )
    }

    /// Limit the refresh to the columns that changed since the last toolbar of this kind.
    #[inline(never)]
    unsafe fn window(&mut self, history: *mut History) {
        const PORTRAIT: u8 = 0;
        const TOOLBAR: u8 = 6;
        if self.target.orientation != PORTRAIT {
            return;
        }
        let seed = 2_166_136_261 ^ u32::from(self.inverted);
        let mut window = Window::default();
        let plan = self.layers.overlay.as_deref();
        xp_app_column_damage(history.as_mut(), TOOLBAR, plan, seed, &mut window);
        if window.current == 0 {
            return;
        }
        self.source.previous = window.previous;
        self.source.current = window.current;
        self.source.first = window.first;
        self.source.end = window.end;
        self.source.source.struct_size = size_of::<DisplayHomeSource>() as u32;
    }
}
impl Drop for Direct {
    fn drop(&mut self) {
        if self.installed {
            leaves().source(ptr::null_mut());
        }
    }
}

/// Fill one strip for the panel. The first one is ready before the transfer starts.
#[no_mangle]
unsafe extern "C" fn xp_toolbar_feed(raw: Raw, dest: *mut u8, y: u16, n: u16) -> u32 {
    let frame = &mut *raw.cast::<Direct>();
    let g = BandGeometry::current();
    let (first, count) = (usize::from(y), usize::from(n));
    let valid = dest == frame.strip.pixels()
        && (1..=ROWS).contains(&count)
        && first + count <= g.height
        && if frame.calls == 0 {
            first == g.first() && count == g.first_rows()
        } else {
            frame.paint(dest, y.into(), n.into())
        };
    if !valid {
        freeink_x3_abandon_band();
        return 1;
    }
    if frame.inverted {
        for byte in core::slice::from_raw_parts_mut(dest, count * g.stride) {
            *byte = !*byte;
        }
    }
    frame.calls += 1;
    0
}

/// Paint rows of the native list, or tell how its upload ended.
#[repr(C)]
struct ListRows {
    frame: *mut Body,
    out: *mut u8,
    first: i32,
    count: i32,
}
#[repr(C)]
struct ListDone {
    frame: *mut Body,
    source: *const recipe::Source,
    bands: u32,
}
#[repr(C)]
struct Defer {
    /// Null for the direct toolbar.
    list: *mut Body,
    baseline: *mut Baseline,
}

impl Update {
    /// The panel only knows the baseline inside the update.
    unsafe fn of(baseline: *mut Baseline) -> *mut Self {
        baseline
            .byte_sub(core::mem::offset_of!(Update, baseline))
            .cast()
    }
    unsafe fn paint(&mut self, out: *mut u8, first: i32, count: i32) -> bool {
        match self.kind {
            Kind::Direct => self.body.direct.paint(out, first, count),
            Kind::List => super::prepare(
                Prepare::ListRows,
                &mut ListRows {
                    frame: &mut self.body,
                    out,
                    first,
                    count,
                },
            ),
            Kind::Empty => false,
        }
    }
    unsafe fn reader(&self) -> *const c_void {
        let owner = (*self.source).owner.get();
        if self.kind == Kind::Direct {
            (*owner.cast::<recipe::Receipt>()).reader()
        } else {
            (*owner.cast::<list::Receipt>()).reader().cast()
        }
    }
    /// Give one reference back. The last one frees the update.
    unsafe fn release(this: *mut Self) {
        (*this).references -= 1;
        if (*this).references == 0 {
            drop(Box::from_raw(this));
        }
    }
}
impl Drop for Update {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.open);
            if !self.page.is_null() {
                xp_epub_release_page(self.page);
            }
            match self.kind {
                Kind::Direct => ManuallyDrop::drop(&mut self.body.direct),
                Kind::List => {
                    super::xp_native_toolbar_prepare(
                        Prepare::ListDrop,
                        ptr::from_mut(&mut self.body).cast(),
                    );
                }
                Kind::Empty => {}
            }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn xp_toolbar_baseline_release(baseline: *mut Baseline) {
    Update::release(Update::of(baseline));
}
#[no_mangle]
unsafe extern "C" fn xp_toolbar_pending_paint(
    raw: Raw,
    out: *mut u8,
    first: i32,
    count: i32,
) -> bool {
    (*raw.cast::<Update>()).paint(out, first, count)
}

/// The update whose rows the panel still needs, if a toolbar owns the baseline.
unsafe fn pending() -> Option<NonNull<Update>> {
    let baseline = NonNull::new(xp_native_pending_baseline())?;
    let ours: unsafe extern "C" fn(*mut Baseline) = xp_toolbar_baseline_release;
    (baseline.as_ref().release as usize == ours as usize)
        .then(|| NonNull::new(Update::of(baseline.as_ptr())))?
}

/// The page of the pending toolbar that the panel shows now.
pub(in crate::app::epub) unsafe fn page() -> Option<NonNull<FrozenPage>> {
    let update = pending()?;
    let update = update.as_ref();
    (!update.source.is_null() && update.source == xp_native_recorded_source())
        .then(|| NonNull::new(update.page))?
}

/// Whether `page` and the orientation are those of this reader's pending toolbar.
pub(super) unsafe fn matches(
    reader: &EpubSession,
    held: NonNull<FrozenPage>,
    orientation: u8,
) -> bool {
    page() == Some(held)
        && orientation == direct::orientation()
        && pending().is_some_and(|u| ptr::eq(u.as_ref().reader().cast(), reader))
}

/// Lend the rows of the toolbar whose baseline the panel still needs. The visitor may settle
/// that baseline, so hold a reference until it returns.
pub(super) unsafe fn borrow(source: *const c_void, visit: Use, context: Raw) -> bool {
    let (Some(update), Some(visit)) = (pending(), visit) else {
        return false;
    };
    let update = update.as_ptr();
    if !ptr::eq((*update).source.cast(), source) {
        return false;
    }
    (*update).references += 1;
    let mut rows = Rows {
        owner: update.cast(),
        paint: xp_toolbar_pending_paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    Update::release(update);
    true
}

/// One prepared toolbar. Dropping it takes the strip back from the panel.
pub(super) struct Frame(Box<Update>);
impl Frame {
    #[inline(never)]
    pub(super) unsafe fn new(deferred: bool) -> Option<Self> {
        allocate(|out: *mut Update| {
            out.write(Update {
                body: Body {
                    list: MaybeUninit::uninit(),
                },
                baseline: Baseline {
                    release: xp_toolbar_baseline_release,
                    transfer: ptr::null_mut(),
                },
                page: ptr::null_mut(),
                open: ManuallyDrop::new(OpenPage::new()),
                references: 1,
                source: ptr::null(),
                kind: Kind::Empty,
                deferred,
            })
        })
        .map(Self)
    }

    /// Take the recorded layers and lend them to the panel.
    #[inline(never)]
    pub(super) unsafe fn direct(
        &mut self,
        layers: Box<Layers>,
        source: *const recipe::Source,
        history: *mut History,
    ) -> bool {
        let Some(direct) = Direct::new(layers) else {
            return false;
        };
        self.0.body.direct = ManuallyDrop::new(direct);
        self.0.kind = Kind::Direct;
        self.0.source = source;
        let direct = ptr::from_mut(&mut *self.0.body.direct);
        if !Direct::install(direct) {
            return false;
        }
        (*direct).window(history);
        true
    }

    /// Build the native list in this update and lend it to the panel.
    pub(super) unsafe fn list(&mut self, request: &mut super::List) -> bool {
        request.frame = ptr::from_mut(&mut self.0.body).cast();
        self.0.kind = Kind::List;
        super::prepare(Prepare::List, request)
    }

    /// The panel can start. Touch now meets the new dialog, and a replay can share the page.
    pub(super) unsafe fn ready(
        &mut self,
        reader: &EpubSession,
        page: NonNull<FrozenPage>,
        popup: Raw,
    ) {
        if !popup.is_null() {
            dialog::publish(popup);
        }
        self.0.page = page.as_ptr();
        self.0.open.record(reader, page);
    }

    /// Publish the receipt after a complete upload. The panel may keep the update until its
    /// baseline is written. False means that the previous toolbar is still the shown one.
    #[inline(never)]
    pub(super) unsafe fn release(mut self, previous: *const recipe::Source) -> bool {
        let update = &mut *self.0;
        let (committed, bands) = if update.kind == Kind::Direct {
            let bands = update.body.direct.calls;
            let committed = bands as usize >= BandGeometry::current().height.div_ceil(ROWS);
            if !committed {
                // The refresh clears the source even when the upload fails.
                update.source = ptr::null();
            }
            publish_source(if committed { update.source } else { previous });
            (committed, bands)
        } else {
            let mut done = ListDone {
                frame: &mut update.body,
                source: ptr::null(),
                bands: 0,
            };
            super::prepare(Prepare::ListDone, &mut done);
            update.source = done.source;
            (true, done.bands)
        };
        log::message(
            leaves(),
            2,
            b"FBF",
            format_args!("Reader toolbar bands={bands}"),
        );
        if update.deferred && self.defer() {
            // The panel gives this reference back through the baseline.
            let _ = Box::into_raw(self.0);
        }
        committed
    }

    unsafe fn defer(&mut self) -> bool {
        // The panel finds the whole update again from its baseline.
        let update: *mut Update = &mut *self.0;
        let baseline = ptr::addr_of_mut!((*update).baseline);
        let update = &mut *update;
        let direct = update.kind == Kind::Direct;
        if direct && !update.body.direct.installed {
            return false;
        }
        let deferred = super::prepare(
            Prepare::Defer,
            &mut Defer {
                list: if direct {
                    ptr::null_mut()
                } else {
                    &mut update.body
                },
                baseline,
            },
        );
        if deferred && direct {
            (*update.body.direct).installed = false;
        }
        deferred
    }
}
