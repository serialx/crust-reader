//! A resident mono plan owns one strip. Only the frozen portion can outlive
//! recording. The display and live visitors borrow their descriptors synchronously.
extern crate alloc;
use crate::{
    app::{
        abi,
        epub::{
            band_geometry::BandGeometry,
            display::{Physical, Query},
        },
        resources::Buffer,
        stable_owner::allocate,
        App,
    },
    display_source::DisplaySource,
    font_runtime::{scanning, screen::*},
    page_render::direct::{xp_native_render_target, Target},
    ui_plan::{self as plan, files, Plan, Recorder},
};
use alloc::boxed::Box;
use core::{
    ffi::c_void,
    mem::{align_of, offset_of, size_of, MaybeUninit},
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    ffi::SceneView,
    scene::{Kind, Refresh, Scene},
};

type Raw = *mut c_void;
pub(in crate::app) use crate::app::presentation_source::{
    xp_native_replay_publish, Operations, Replay, Rows, Use,
};

extern "C" {
    pub(in crate::app) fn xp_native_splash_adopt(
        out: Raw,
        frame: Raw,
        operations: *const Operations,
    );
    /// Make a source that stays at its address the source of the screen. Null names none.
    pub(in crate::app) fn xp_native_source_publish(source: *const c_void);
    /// Clear the source of the screen if `owner` published it with its replay.
    pub(in crate::app) fn xp_native_source_forget(owner: Raw);
    fn freeink_x3_abandon_band();
}

const ROWS: u16 = 80;
const BUDGET: usize = 24 * 1024;
const KERNING: u8 = 1;

pub(in crate::app) type FrozenOwner = Box<Frozen>;
pub(in crate::app) struct Frozen {
    plan: Box<Plan>,
    strip: Buffer,
    target: GlyphTarget,
    charge: u16,
}

struct Frame {
    frozen: Frozen,
    generation: u32,
    calls: u32,
    completed: u16,
    inverted: bool,
}

// Retain the allocation boundaries of StartupBands and ListBandPresentation.
// Reserve the owner before checking admission or allocating its dependencies.
#[repr(C)]
struct Storage<const N: usize> {
    frame: Frame,
    reserved: [MaybeUninit<u8>; N],
}
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
const _: () = {
    // Each owner allocates Storage itself, including alignment padding.
    assert!(offset_of!(Boot, frame) == 0 && size_of::<Boot>() >= 388);
    assert!(offset_of!(Screen, frame) == 0 && size_of::<Screen>() >= 328);
    assert!(offset_of!(ReplayFrame, frame) == 0 && size_of::<ReplayFrame>() >= 248);
    assert!(size_of::<Operations>() == 7 * size_of::<usize>());
    assert!(size_of::<Rows>() == 4 * size_of::<usize>());
    assert!(offset_of!(DisplaySource, ctx) == size_of::<usize>());
};
type Boot = Storage<{ 388 - size_of::<Frame>() }>;
type Screen = Storage<{ 328 - size_of::<Frame>() }>;
type ReplayFrame = Storage<{ 248 - size_of::<Frame>() }>;
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = {
    assert!(
        size_of::<Boot>() == 388
            && size_of::<ReplayFrame>() == 248
            && size_of::<Frozen>() == 76
            && size_of::<Screen>() == 328
    );
    assert!(size_of::<Operations>() == 28 && align_of::<Operations>() == 4);
    assert!(offset_of!(Operations, band) == 0 && offset_of!(Operations, release) == 4);
    assert!(offset_of!(Operations, prepare) == 8 && offset_of!(Operations, release_pixels) == 12);
    assert!(
        offset_of!(Operations, scratch) == 16
            && offset_of!(Operations, bytes) == 20
            && offset_of!(Operations, all_prepared) == 24
    );
    assert!(size_of::<Rows>() == 16 && align_of::<Rows>() == 4);
    assert!(
        offset_of!(Rows, owner) == 0
            && offset_of!(Rows, paint) == 4
            && offset_of!(Rows, popup) == 8
            && offset_of!(Rows, scratch) == 12
    );
    assert!(size_of::<DisplaySource>() == 24 && align_of::<DisplaySource>() == 4);
    assert!(
        offset_of!(DisplaySource, struct_size) == 0
            && offset_of!(DisplaySource, ctx) == 4
            && offset_of!(DisplaySource, scratch) == 8
    );
    assert!(
        offset_of!(DisplaySource, capacity) == 12
            && offset_of!(DisplaySource, rows) == 16
            && offset_of!(DisplaySource, width) == 18
            && offset_of!(DisplaySource, paint) == 20
    );
};

pub(in crate::app) unsafe fn target() -> Target {
    let mut page = MaybeUninit::uninit();
    let cache = xp_native_render_target(page.as_mut_ptr()) != 0;
    let mut page = page.assume_init();
    if cache {
        page.glyphs.scanning = scanning(page.fonts);
    }
    page
}

unsafe fn generation(page: &Target) -> u32 {
    (*(*page.fonts).registry.generation).load(Ordering::Acquire)
}

// The caller holds the render lock. The recorder and its labels expire
// before the first transfer. A reload must rebuild all placements.
#[inline(never)]
pub(in crate::app) unsafe fn record(
    page: &Target,
    scene: &SceneView,
    recorder: &Recorder,
) -> Option<(Box<Plan>, u32)> {
    let t = &page.glyphs;
    let fonts = page.fonts;
    for retry in [false, true] {
        let raw = plan::xp_ui_plan_create(t.width as u16, t.height as u16, BUDGET);
        let mut plan = Box::from_raw(NonNull::new(raw)?.as_ptr());
        let raw = ptr::from_mut(&mut *plan);
        if !(if retry {
            xp_font_screen_pin_resident(fonts)
        } else {
            xp_font_screen_scan_pixels(fonts)
        }) {
            return None;
        }
        let mut captured = generation(page);
        let mut truncated = false;
        let ready = plan::xp_ui_plan_scene(
            raw,
            scene,
            t.orientation,
            t.clip,
            recorder,
            Some(&mut truncated),
        );
        if retry {
            if !xp_font_screen_end(fonts) {
                return None;
            }
        } else {
            let stable = ready && captured == generation(page);
            match xp_font_screen_load_pixels(
                fonts,
                KERNING,
                if stable { raw.cast() } else { ptr::null_mut() },
            ) {
                ScreenPixels::Failed => return None,
                ScreenPixels::Reloaded => continue,
                ScreenPixels::Resident => {}
                admission @ (ScreenPixels::Bound | ScreenPixels::Degraded) => {
                    if matches!(admission, ScreenPixels::Degraded) {
                        log_failure(b"List used built-in glyphs for unavailable SD characters");
                    }
                    captured = generation(page);
                }
            }
        }
        if truncated {
            log_failure(b"List stopped at a refused item");
        }
        if ready && plan::xp_ui_plan_ready(&plan) && generation(page) == captured {
            return Some((plan, captured));
        }
        return None;
    }
    None
}

pub(in crate::app) unsafe fn log_failure(message: &[u8]) {
    if let Some(app) = crate::app::app() {
        app.epub.log_line(
            1,
            abi::Text::from_bytes(b"FBF"),
            abi::Text::from_bytes(message),
        );
    }
}

impl<const N: usize> Storage<N> {
    // The splash replay runs near its stack bound. Add no frame of its own here.
    #[inline(always)]
    unsafe fn prepare(
        app: &App,
        scene: &Scene<'_>,
        recorder: &Recorder,
        allow_inverted: bool,
    ) -> Option<Box<Self>> {
        let mut slot = allocate::<MaybeUninit<Self>>(|p| p.write(MaybeUninit::uninit()))?;
        // Both layouts start with the frame. The unused tail is MaybeUninit.
        let frame = ptr::addr_of_mut!((*slot.as_mut_ptr()).frame);
        Frame::prepare(frame, app, scene, recorder, allow_inverted)?;
        Some(slot.assume_init())
    }
}

impl Frame {
    #[inline(never)]
    unsafe fn prepare(
        out: *mut Self,
        app: &App,
        scene: &Scene<'_>,
        recorder: &Recorder,
        allow_inverted: bool,
    ) -> Option<()> {
        let inverted = app.epub.query(Query::Inverted) != 0;
        if app.epub.query(Query::UsesBandPath) == 0
            || (inverted && !allow_inverted)
            || scene.commands.first()?.kind != Kind::Clear as u8
        {
            return None;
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
            return None;
        }
        let strip = Buffer::allocate(
            app.resources,
            abi::MEMORY_DEFAULT,
            g.stride * usize::from(ROWS),
        )?;
        let metrics = files::xp_font_files_begin(page.fonts);
        let recorded = record(&page, &super::wire(scene), recorder);
        let result = recorded.and_then(|(plan, generation)| {
            let charge = plan::xp_ui_plan_bytes(&plan) as u16;
            let mut frozen = Frozen {
                plan,
                strip,
                target: page.glyphs,
                charge,
            };
            frozen.paint(g.first() as i32, g.first_rows() as i32)?;
            out.write(Frame {
                frozen,
                generation,
                calls: 0,
                completed: 0,
                inverted,
            });
            Some(())
        });
        if metrics {
            files::xp_font_files_cancel(page.fonts)
        }
        if result.is_none() {
            log_failure(b"Cannot record list");
        }
        result
    }

    /// Install the feed, refresh and detach it.
    #[inline(always)]
    unsafe fn send(&mut self, app: &App, boot: bool) -> Option<()> {
        let leaves = app.epub;
        let fonts = app
            .resources
            .font_owner
            .get()
            .cast::<crate::font_registry::Owner>();
        let generation = &*(*fonts).registry.generation;
        let captured = self.generation;
        let inverted = self.inverted;
        let stable = || {
            inverted == (leaves.query(Query::Inverted) != 0)
                && generation.load(Ordering::Acquire) == captured
        };
        if !stable() {
            return None;
        }
        let mut source = DisplaySource {
            struct_size: size_of::<DisplaySource>() as u32,
            scratch: self.frozen.strip.as_ptr(),
            capacity: self.frozen.strip.len() as u32,
            rows: ROWS,
            width: self.frozen.target.width as u16,
            ctx: ptr::from_mut(self).cast(),
            paint: Some(xp_list_feed),
        };
        if !leaves.source(&mut source) {
            return None;
        }
        let valid = stable();
        if valid {
            (app.resources.refresh)(Refresh::Fast as u8);
            if boot {
                crate::app::epub::book_owner::log::with_tail(
                    leaves,
                    2,
                    b"FBF",
                    format_args!("Boot bands={}", self.calls),
                    &[],
                );
            }
        }
        leaves.source(ptr::null_mut());
        valid.then_some(())
    }
}

impl Frozen {
    unsafe fn paint(&mut self, first: i32, count: i32) -> Option<*mut u8> {
        let t = &mut self.target;
        if first < 0 || !(1..=i32::from(ROWS)).contains(&count) || first > t.height - count {
            return None;
        }
        t.buffer = self.strip.as_ptr();
        t.buffer_len = (count * t.stride) as u32;
        t.origin_y = first;
        t.rows = count;
        t.strip = 1;
        plan::xp_ui_plan_replay(&self.plan, t).then_some(t.buffer)
    }
}

// Called only from the installed source, with exclusive access to its strip.
#[no_mangle]
unsafe extern "C" fn xp_list_feed(raw: Raw, dest: *mut u8, y: u16, n: u16) -> u32 {
    let f = &mut *raw.cast::<Frame>();
    let g = BandGeometry::current();
    let (first, count) = (usize::from(y), usize::from(n));
    if dest != f.frozen.strip.as_ptr()
        || !(1..=ROWS).contains(&n)
        || first + count > g.height
        || (if f.calls == 0 {
            first != g.first() || count != g.first_rows()
        } else {
            f.frozen.paint(y.into(), n.into()).is_none()
        })
    {
        if g.width != 800 || crate::app::app().unwrap().epub.query(Query::IsUc8279) == 0 {
            freeink_x3_abandon_band()
        }
        return 1;
    }
    let offset = if g.first() == 0 {
        first
    } else {
        g.height - first - count
    };
    if offset == usize::from(f.completed) {
        f.completed += n
    }
    if f.inverted {
        for b in core::slice::from_raw_parts_mut(dest, count * g.stride) {
            *b = !*b
        }
    }
    f.calls += 1;
    0
}

#[inline(never)]
pub(in crate::app) unsafe fn present(
    app: &App,
    scene: &Scene<'_>,
    recorder: &Recorder,
) -> Option<()> {
    Boot::prepare(app, scene, recorder, false)?
        .frame
        .send(app, true)
}

/// Show one message page of a reader, also on an inverted panel.
#[inline(never)]
pub(in crate::app) unsafe fn show(app: &App, scene: &Scene<'_>, recorder: &Recorder) -> Option<()> {
    Screen::prepare(app, scene, recorder, true)?
        .frame
        .send(app, false)
}

#[inline(always)]
pub(in crate::app) unsafe fn freeze(
    app: &App,
    scene: &Scene<'_>,
    recorder: &Recorder,
) -> Option<Box<Frozen>> {
    let owner = ReplayFrame::prepare(app, scene, recorder, true)?;
    let slot = allocate::<MaybeUninit<Frozen>>(|p| p.write(MaybeUninit::uninit()))?;
    Some(Box::write(slot, owner.frame.frozen))
}

// A visitor or a detached handle owns the frame exclusively. Only the
// detached handle can call release, once, after the last scratch loan.
#[no_mangle]
unsafe extern "C" fn xp_list_frozen_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    (*raw.cast::<Frozen>())
        .paint(first, count)
        .unwrap_or(ptr::null_mut())
}
#[no_mangle]
unsafe extern "C" fn xp_list_frozen_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Frozen>()))
}
#[no_mangle]
unsafe extern "C" fn xp_list_frozen_scratch(raw: Raw) -> *mut u8 {
    (*raw.cast::<Frozen>()).strip.as_ptr()
}
#[no_mangle]
unsafe extern "C" fn xp_list_frozen_bytes(raw: Raw) -> usize {
    usize::from((*raw.cast::<Frozen>()).charge)
}
#[no_mangle]
unsafe extern "C" fn xp_detached_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    let pixels = xp_list_frozen_band(raw, first, count);
    if pixels.is_null() || out.is_null() {
        return false;
    }
    if out.cast_const() != pixels {
        ptr::copy_nonoverlapping(
            pixels,
            out,
            (count * (*raw.cast::<Frozen>()).target.stride) as usize,
        )
    }
    true
}

static BASIC: Operations = Operations {
    band: xp_list_frozen_band,
    release: xp_list_frozen_release,
    prepare: None,
    release_pixels: None,
    scratch: Some(xp_list_frozen_scratch),
    bytes: Some(xp_list_frozen_bytes),
    all_prepared: false,
};
static PREPARED: Operations = Operations {
    all_prepared: true,
    ..BASIC
};

pub(in crate::app) unsafe fn deliver(
    mut frozen: Box<Frozen>,
    visit: Use,
    context: Raw,
    out: Raw,
    guaranteed: bool,
) {
    if let Some(visit) = visit {
        let scratch = frozen.strip.as_ptr();
        let mut rows = Rows {
            owner: ptr::from_mut(&mut *frozen).cast(),
            paint: xp_detached_paint,
            popup: None,
            scratch,
        };
        visit(context, &mut rows);
    } else {
        xp_native_splash_adopt(
            out,
            Box::into_raw(frozen).cast(),
            if guaranteed { &PREPARED } else { &BASIC },
        );
    }
}

/// Record a page again and lend it to `visit` or give it to `out`.
#[inline(never)]
pub(in crate::app) unsafe fn replay(
    app: &App,
    scene: &Scene<'_>,
    recorder: &Recorder,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let Some(visit) = visit else {
        let Some(frozen) = freeze(app, scene, recorder) else {
            return false;
        };
        deliver(frozen, None, context, out, true);
        return true;
    };
    // A visitor needs no second owner, so a low heap must not refuse one.
    let Some(mut owner) = ReplayFrame::prepare(app, scene, recorder, true) else {
        return false;
    };
    let mut rows = Rows {
        owner: ptr::from_mut(&mut owner.frame.frozen).cast(),
        paint: xp_detached_paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    true
}

// The list screens move to these parts one by one. Some have no user yet.
#[allow(dead_code)]
pub(in crate::app) mod layered;
#[allow(dead_code)]
pub(in crate::app) mod layers;
#[allow(dead_code)]
pub(in crate::app) mod leaves;
#[allow(dead_code)]
pub(in crate::app) mod memo;
#[allow(dead_code)]
mod progress;
pub(in crate::app) mod publication;
#[allow(dead_code)]
pub(in crate::app) mod record;
#[allow(dead_code)]
pub(in crate::app) mod sleep_copy;
