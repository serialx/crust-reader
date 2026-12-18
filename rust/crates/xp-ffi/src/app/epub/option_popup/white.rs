//! The render lock protects the live widget until capture. Repeated
//! consumers retain only the copied labels and their frozen viewport.
extern crate alloc;
use super::*;
use crate::{
    app::{
        abi,
        epub::{
            band_geometry::BandGeometry,
            render_resources::physical::{Physical, Query},
        },
        resources::Buffer,
        stable_owner::allocate,
    },
    display_source::DisplaySource,
    font_runtime::screen::PixelCheck,
    ui_plan::{
        files, xp_ui_plan_bytes, xp_ui_plan_create, xp_ui_plan_ready, xp_ui_plan_replay, Plan,
    },
};
use alloc::boxed::Box;
use core::{ptr, sync::atomic::Ordering};
use xp_core::glyph::GlyphTarget;

// Preserve the original one-slot array charge (header, count and pointer).
const OVERHEAD: usize = 16;
const BUDGET: usize = 24 * 1024 - OVERHEAD;
extern "C" {
    fn xp_native_dictionary_record_begin(storage: *mut usize, plan: *mut c_void);
    fn xp_native_dictionary_record_end(storage: *mut usize);
}

unsafe fn record(source: &Source, captured: &mut u32, sd: bool) -> Option<Box<Plan>> {
    let app = crate::app::app()?;
    let g = BandGeometry::current();
    let raw = xp_ui_plan_create(g.width as u16, g.height as u16, BUDGET);
    let mut plan = Box::from_raw(NonNull::new(raw)?.as_ptr());
    let fonts = app
        .resources
        .font_owner
        .get()
        .cast::<crate::font_registry::Owner>();
    let generation = &*(*fonts).registry.generation;
    let pin = if sd {
        if !files::xp_font_files_begin(fonts) {
            return None;
        }
        None
    } else if let Some(pin) = PixelCheck::begin(fonts) {
        Some(pin)
    } else {
        return None;
    };
    let scanned = generation.load(Ordering::Acquire);
    let mut scope = MaybeUninit::<[usize; 4]>::uninit();
    xp_native_dictionary_record_begin(scope.as_mut_ptr().cast(), ptr::from_mut(&mut *plan).cast());
    hints(app.resources);
    let painted = compose(app.resources, source, &XP_EPUB_OPTIONS);
    xp_native_dictionary_record_end(scope.as_mut_ptr().cast());
    if let Some(pin) = pin {
        if pin.finish().is_none() || !painted || scanned != generation.load(Ordering::Acquire) {
            return None;
        }
    } else {
        // There is no list under the dialog. Bind the recorded glyphs and
        // kerning only while the frame still has its original font table.
        let mut degraded = false;
        let ready = painted
            && scanned == *captured
            && scanned == generation.load(Ordering::Acquire)
            && files::bind(fonts, &mut plan, false, &mut degraded);
        files::xp_font_files_cancel(fonts);
        if !ready {
            return None;
        }
        if degraded {
            (app.epub.log)(
                1,
                Text::from_bytes(b"FBF"),
                Text::from_bytes(b"Popup used built-in glyphs for unavailable SD characters"),
            );
        }
        *captured = generation.load(Ordering::Acquire);
    }
    xp_ui_plan_ready(&plan).then_some(plan)
}

type Raw = *mut c_void;
type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
#[repr(C)]
pub(super) struct Access {
    commit: unsafe extern "C" fn(Raw, i32, u8, Replay),
    painted: unsafe extern "C" fn(Raw, *mut u8) -> i32,
    save: unsafe extern "C" fn(Raw) -> Raw,
    release: unsafe extern "C" fn(Raw),
    deliver: unsafe extern "C" fn(Raw, &Operations, Use, Raw, Raw),
}

// DetachedRows::Operations, borrowed for the entire life of the loan.
#[repr(C)]
struct Operations {
    band: unsafe extern "C" fn(&mut Dialog, i32, i32) -> *const u8,
    release: unsafe extern "C" fn(*mut Dialog),
    prepare: Option<unsafe extern "C" fn(&mut Dialog) -> bool>,
    release_pixels: Option<unsafe extern "C" fn(&mut Dialog)>,
    scratch: Option<unsafe extern "C" fn(&mut Dialog) -> *mut u8>,
    bytes: unsafe extern "C" fn(&Dialog) -> usize,
    all_prepared: bool,
}

struct Recorded {
    plan: Box<Plan>,
    generation: u32,
}

struct Frame {
    recorded: Box<Recorded>,
    strip: Buffer,
    target: GlyphTarget,
    inverted: bool,
    first: bool,
}

// Reserve each owner before its dependencies, so a refused allocation
// never starts recording or changes the live viewport.
unsafe fn reserve<T>() -> Option<Box<MaybeUninit<T>>> {
    allocate(|p: *mut MaybeUninit<T>| p.write(MaybeUninit::uninit()))
}

impl Frame {
    #[inline(never)]
    unsafe fn new(source: &Source) -> Option<Box<Self>> {
        let app = crate::app::app()?;
        let frame = reserve()?;
        let mut page = MaybeUninit::uninit();
        crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
        let page = page.assume_init();
        let t = page.glyphs;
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
        let mut generation = (*(*page.fonts).registry.generation).load(Ordering::Acquire);
        let strip = Buffer::allocate(app.resources, abi::MEMORY_DEFAULT, g.stride * 80)?;
        let slot = reserve()?;
        let sd = crate::font_sd::control(page.fonts)
            .face(XP_EPUB_OPTIONS.rows.ui_font)
            .is_some();
        let plan = record(source, &mut generation, sd)?;
        let recorded = Box::write(slot, Recorded { plan, generation });
        Some(Box::write(
            frame,
            Self {
                recorded,
                strip,
                target: t,
                inverted: page.inverted != 0,
                first: true,
            },
        ))
    }

    unsafe fn paint(&mut self, first: i32, rows: i32) -> bool {
        let t = &mut self.target;
        if first < 0 || !(1..=80).contains(&rows) || first > t.height - rows {
            return false;
        }
        t.buffer = self.strip.as_ptr();
        t.buffer_len = (rows * t.stride) as u32;
        t.origin_y = first;
        t.rows = rows;
        t.strip = 1;
        ptr::write_bytes(t.buffer, 255, t.buffer_len as usize);
        xp_ui_plan_replay(&self.recorded.plan, t)
    }
}

unsafe extern "C" fn feed(raw: Raw, dest: *mut u8, first: u16, rows: u16) -> u32 {
    let f = &mut *raw.cast::<Frame>();
    let valid = dest == f.strip.as_ptr()
        && if f.first {
            let g = BandGeometry::current();
            f.first = false;
            usize::from(first) == g.first() && usize::from(rows) == g.first_rows()
        } else {
            f.paint(first.into(), rows.into())
        };
    if !valid {
        if f.target.width == 800 && crate::app::app().unwrap().epub.query(Query::IsUc8279) != 0 {
            return 1;
        }
        super::super::render_resources::renderer::source_lost();
    }
    if f.inverted {
        for b in core::slice::from_raw_parts_mut(dest, f.target.buffer_len as usize) {
            *b = !*b;
        }
    }
    0
}

#[inline(never)]
pub(super) unsafe fn present(live: Raw) -> Option<()> {
    let app = crate::app::app()?;
    let leaves = app.epub;
    let access = &XP_EPUB_OPTIONS.rows;
    let selection = (access.selection)(live);
    let mut frame = Frame::new(&Source {
        live,
        saved: ptr::null(),
        selection,
    })?;
    let g = BandGeometry::current();
    let fonts = app
        .resources
        .font_owner
        .get()
        .cast::<crate::font_registry::Owner>();
    let generation = &*(*fonts).registry.generation;
    if !frame.paint(g.first() as i32, g.first_rows() as i32)
        || frame.inverted != (leaves.query(Query::Inverted) != 0)
        || frame.recorded.generation != generation.load(Ordering::Acquire)
    {
        return None;
    }
    let mut source = DisplaySource {
        struct_size: core::mem::size_of::<DisplaySource>() as u32,
        scratch: frame.strip.as_ptr(),
        capacity: (80 * g.stride) as u32,
        rows: 80,
        width: g.width as u16,
        ctx: ptr::from_mut(&mut *frame).cast(),
        paint: Some(feed),
    };
    if !leaves.source(&mut source) {
        return None;
    }
    if frame.recorded.generation == generation.load(Ordering::Acquire) {
        (XP_EPUB_OPTIONS.publish)(live);
        (app.resources.refresh)(xp_ui::scene::Refresh::Fast as u8);
        (access.white.commit)(live, selection, frame.target.orientation, replay);
    }
    leaves.source(ptr::null_mut());
    Some(())
}

struct Dialog {
    frame: Option<Box<Frame>>,
    saved: Raw,
    selection: i32,
    orientation: u8,
}

unsafe extern "C" fn band(dialog: &mut Dialog, first: i32, count: i32) -> *const u8 {
    if let Some(f) = dialog.frame.as_mut() {
        if f.paint(first, count) {
            return f.strip.as_ptr();
        }
    }
    ptr::null()
}

unsafe extern "C" fn release(raw: *mut Dialog) {
    let dialog = Box::from_raw(raw);
    if !dialog.saved.is_null() {
        (XP_EPUB_OPTIONS.rows.white.release)(dialog.saved);
    }
}
unsafe extern "C" fn bytes(dialog: &Dialog) -> usize {
    dialog
        .frame
        .as_ref()
        .map_or(0, |f| xp_ui_plan_bytes(&f.recorded.plan) + OVERHEAD)
}
unsafe extern "C" fn retire(dialog: &mut Dialog) {
    dialog.frame = None;
}

unsafe fn oriented(orientation: u8, source: &Source) -> Option<Box<Frame>> {
    let leaves = crate::app::app()?.epub;
    let mut page = MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
    (leaves.render_orientation)(orientation);
    let frame = Frame::new(source);
    (leaves.render_orientation)(page.assume_init().glyphs.orientation);
    frame
}

unsafe extern "C" fn prepare(dialog: &mut Dialog) -> bool {
    if dialog.frame.is_none() {
        dialog.frame = oriented(
            dialog.orientation,
            &Source {
                live: ptr::null_mut(),
                saved: dialog.saved,
                selection: dialog.selection,
            },
        );
    }
    dialog.frame.is_some()
}

unsafe extern "C" fn replay(live: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    static ONCE: Operations = Operations {
        band,
        release,
        prepare: None,
        release_pixels: None,
        scratch: None,
        bytes,
        all_prepared: false,
    };
    static REPEAT: Operations = Operations {
        prepare: Some(prepare),
        release_pixels: Some(retire),
        ..ONCE
    };
    let access = &XP_EPUB_OPTIONS.rows.white;
    let mut orientation = 0;
    let selection = (access.painted)(live, &mut orientation);
    let Some(mut dialog) = allocate(|p: *mut Dialog| {
        p.write(Dialog {
            frame: None,
            selection,
            orientation,
            saved: ptr::null_mut(),
        })
    }) else {
        return false;
    };
    dialog.frame = oriented(
        orientation,
        &Source {
            live,
            saved: ptr::null(),
            selection,
        },
    );
    if dialog.frame.is_none() {
        return false;
    }
    if repeat {
        dialog.saved = (access.save)(live);
        if dialog.saved.is_null() {
            return false;
        }
    }
    (access.deliver)(
        Box::into_raw(dialog).cast(),
        if repeat { &REPEAT } else { &ONCE },
        visit,
        context,
        out,
    );
    true
}
