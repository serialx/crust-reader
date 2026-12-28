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
        scene::list::{Operations, Replay, Use},
        stable_owner::allocate,
    },
    display_source::DisplaySource,
    font_runtime::screen::{self, PixelCheck, ScreenPixels},
    page_render::direct::Target,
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

unsafe fn record(
    source: &Source,
    captured: &mut u32,
    sd: bool,
    budget: usize,
) -> Option<Box<Plan>> {
    let app = crate::app::app()?;
    let g = BandGeometry::current();
    let raw = xp_ui_plan_create(g.width as u16, g.height as u16, budget);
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
            app.epub.log_line(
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
#[repr(C)]
pub(super) struct Access {
    commit: unsafe extern "C" fn(Raw, i32, u8, Replay),
    painted: unsafe extern "C" fn(Raw, *mut u8) -> i32,
    /// The number of options. The first visible one goes to the pointer.
    pub(super) window: unsafe extern "C" fn(*const c_void, *mut i32) -> i32,
}

struct Recorded {
    plan: Box<Plan>,
    generation: u32,
}

struct Frame {
    // The dialog owns a boxed recording. A notice borrows its default-heap
    // slot only through synchronous detach.
    recorded: NonNull<Recorded>,
    strip: Buffer,
    target: GlyphTarget,
    inverted: bool,
    calls: u16,
}

pub(super) struct DialogFrame(Frame);

impl DialogFrame {
    /// Draw the dialog over the band that `base` writes. Null if either is lost.
    pub(super) unsafe fn over(
        &mut self,
        first: i32,
        rows: i32,
        base: impl FnOnce(*mut u8) -> bool,
    ) -> *const u8 {
        if self.0.paint_over(first, rows, |strip, _| base(strip)) {
            self.0.strip.as_ptr()
        } else {
            ptr::null()
        }
    }
    pub(super) unsafe fn bytes(&self) -> usize {
        xp_ui_plan_bytes(&self.0.recorded.as_ref().plan) + OVERHEAD
    }
}

impl Drop for DialogFrame {
    fn drop(&mut self) {
        // Only Frame::new constructs this owner, using Box::into_raw.
        unsafe { drop(Box::from_raw(self.0.recorded.as_ptr())) }
    }
}

// NothrowAllocation.cpp uses malloc for both the native frame and the
// one-element array. Keep those requests, including the array count word.
const NOTICE_BYTES: usize = 248;
const _: () = {
    assert!(core::mem::size_of::<Frame>() <= NOTICE_BYTES);
    assert!(core::mem::align_of::<Frame>() == 4);
    assert!(core::mem::size_of::<Recorded>() == OVERHEAD - 8);
    assert!(core::mem::align_of::<Recorded>() == 4);
};

pub(in crate::app) enum Notice<'a> {
    Plain(&'a [u8]),
    ChapterError { label: u16, clip: Rect },
}

impl<'a> From<&'a [u8]> for Notice<'a> {
    fn from(text: &'a [u8]) -> Self {
        Self::Plain(text)
    }
}

#[inline(never)]
unsafe fn record_notice(
    app: &crate::app::App,
    text: &[u8],
    back: Option<Rect>,
    mut captured: u32,
) -> Option<Recorded> {
    let draw = |plan: &mut Plan| {
        if let Some(clip) = back {
            let mut slot = MaybeUninit::uninit();
            let footer = crate::app::hints::Recording::sample(&mut slot, clip, || {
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
        crate::app::popup::measure_notice(app.resources, text, Some(plan));
    };
    let g = BandGeometry::current();
    let raw = xp_ui_plan_create(g.width as u16, g.height as u16, BUDGET);
    let plan = NonNull::new(raw).map(|p| Box::from_raw(p.as_ptr()));
    let fonts = app
        .resources
        .font_owner
        .get()
        .cast::<crate::font_registry::Owner>();
    let generation = &*(*fonts).registry.generation;
    if crate::font_sd::control(fonts)
        .face(XP_EPUB_OPTIONS.rows.ui_font)
        .is_some()
    {
        // The native metrics scope starts even when the plan allocation failed.
        if !files::xp_font_files_begin(fonts) {
            return None;
        }
        let Some(mut plan) = plan else {
            files::xp_font_files_cancel(fonts);
            return None;
        };
        let scanned = generation.load(Ordering::Acquire);
        draw(&mut plan);
        let stable = scanned == captured && scanned == generation.load(Ordering::Acquire);
        let pixels = if stable {
            ptr::from_mut(&mut *plan).cast()
        } else {
            ptr::null_mut()
        };
        const KERNING: u8 = 1;
        let admission = screen::xp_font_screen_load_pixels(fonts, KERNING, pixels);
        match admission {
            ScreenPixels::Bound => (),
            ScreenPixels::Degraded => app.epub.log_line(
                1,
                Text::from_bytes(b"FBF"),
                Text::from_bytes(b"Popup used built-in glyphs for unavailable SD characters"),
            ),
            _ => {
                files::xp_font_files_cancel(fonts);
                return None;
            }
        }
        captured = generation.load(Ordering::Acquire);
        let ready = xp_ui_plan_ready(&plan);
        files::xp_font_files_cancel(fonts);
        ready.then_some(Recorded {
            plan,
            generation: captured,
        })
    } else {
        let mut plan = plan?;
        let pin = PixelCheck::begin(fonts)?;
        let scanned = generation.load(Ordering::Acquire);
        draw(&mut plan);
        pin.finish()?;
        (scanned == generation.load(Ordering::Acquire) && xp_ui_plan_ready(&plan)).then_some(
            Recorded {
                plan,
                generation: captured,
            },
        )
    }
}

#[inline(never)]
pub(in crate::app) unsafe fn notice<'a>(
    app: &crate::app::App,
    notice: impl Into<Notice<'a>>,
) -> Option<()> {
    let (text, back) = match notice.into() {
        Notice::Plain(text) => (text, None),
        Notice::ChapterError { label, clip } => {
            let text = app.resources.translate(label).bytes()?;
            crate::app::popup::measure_notice(app.resources, text, None);
            if (app.runtime.render_owned_by_current_task_retire_p18)() == 0 {
                return None;
            }
            (text, Some(clip))
        }
    };
    // Chapter errors have no retained dialog. The panel borrows the frame
    // only through the synchronous refresh and detach below. Clippings
    // keeps its original allocation and failure order.
    let mut local = MaybeUninit::<Frame>::uninit();
    let owner;
    let frame = if back.is_some() {
        local.as_mut_ptr()
    } else {
        owner = Buffer::allocate(app.resources, abi::MEMORY_DEFAULT, NOTICE_BYTES)?;
        owner.as_ptr().cast::<Frame>()
    };
    let page = Frame::target()?;
    let generation = (*(*page.fonts).registry.generation).load(Ordering::Acquire);
    let strip = Buffer::allocate(
        app.resources,
        abi::MEMORY_DEFAULT,
        BandGeometry::current().stride * 80,
    )?;
    let slot = Buffer::allocate(
        app.resources,
        abi::MEMORY_DEFAULT,
        core::mem::size_of::<Recorded>(),
    )?;
    let recorded = record_notice(app, text, back, generation)?;
    // Both frame locations are word-aligned. Initialize only after
    // admission and keep them stable until the display releases the feed.
    let entry = slot.as_ptr().cast::<Recorded>();
    entry.write(recorded);
    frame.write(Frame {
        recorded: NonNull::new_unchecked(entry),
        strip,
        target: page.glyphs,
        inverted: page.inverted != 0,
        calls: 0,
    });
    let mut source = MaybeUninit::uninit();
    if (*frame).install(app, &mut source) == Some(true) {
        refresh(app);
        super::super::book_owner::log::message(
            app.epub,
            2,
            b"FBF",
            format_args!("Action popup bands={}", (*frame).calls),
        );
        detach(app);
    }
    ptr::drop_in_place(entry);
    drop(slot);
    ptr::drop_in_place(frame);
    Some(())
}

// Reserve each owner before its dependencies, so a refused allocation
// never starts recording or changes the live viewport.
unsafe fn reserve<T>() -> Option<Box<MaybeUninit<T>>> {
    allocate(|p: *mut MaybeUninit<T>| p.write(MaybeUninit::uninit()))
}

impl Frame {
    unsafe fn target() -> Option<Target> {
        let mut page = MaybeUninit::uninit();
        crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
        let page = page.assume_init();
        let t = &page.glyphs;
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
        Some(page)
    }

    /// `charge` is the plan of the page below the dialog. Both share the budget.
    #[inline(never)]
    unsafe fn new(source: &Source, charge: usize) -> Option<Box<DialogFrame>> {
        let app = crate::app::app()?;
        let frame = reserve()?;
        let page = Self::target()?;
        let g = BandGeometry::current();
        let mut generation = (*(*page.fonts).registry.generation).load(Ordering::Acquire);
        let strip = Buffer::allocate(app.resources, abi::MEMORY_DEFAULT, g.stride * 80)?;
        // The recording needs its slot and at least one byte.
        let budget = BUDGET
            .checked_sub(charge)
            .filter(|n| *n >= size_of::<usize>())?;
        let slot = reserve()?;
        let sd = crate::font_sd::control(page.fonts)
            .face(XP_EPUB_OPTIONS.rows.ui_font)
            .is_some();
        let plan = record(source, &mut generation, sd, budget)?;
        let recorded = Box::write(slot, Recorded { plan, generation });
        Some(Box::write(
            frame,
            DialogFrame(Self {
                recorded: NonNull::new_unchecked(Box::into_raw(recorded)),
                strip,
                target: page.glyphs,
                inverted: page.inverted != 0,
                calls: 0,
            }),
        ))
    }

    unsafe fn paint(&mut self, first: i32, rows: i32) -> bool {
        self.paint_over(first, rows, |strip, bytes| {
            ptr::write_bytes(strip, 255, bytes);
            true
        })
    }

    unsafe fn paint_over(
        &mut self,
        first: i32,
        rows: i32,
        base: impl FnOnce(*mut u8, usize) -> bool,
    ) -> bool {
        let t = &mut self.target;
        if first < 0 || !(1..=80).contains(&rows) || first > t.height - rows {
            return false;
        }
        t.buffer = self.strip.as_ptr();
        t.buffer_len = (rows * t.stride) as u32;
        t.origin_y = first;
        t.rows = rows;
        t.strip = 1;
        base(t.buffer, t.buffer_len as usize) && xp_ui_plan_replay(&self.recorded.as_ref().plan, t)
    }
}

unsafe extern "C" fn feed(raw: Raw, dest: *mut u8, first: u16, rows: u16) -> u32 {
    let f = &mut *raw.cast::<Frame>();
    let valid = dest == f.strip.as_ptr()
        && if f.calls == 0 {
            let g = BandGeometry::current();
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
    f.calls = f.calls.saturating_add(1);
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
    let access = &XP_EPUB_OPTIONS.rows;
    let selection = (access.selection)(live);
    let mut frame = Frame::new(
        &Source {
            live,
            saved: ptr::null(),
            selection: selection as i16,
            title: false,
        },
        0,
    )?;
    let mut source = MaybeUninit::uninit();
    if frame.0.install(app, &mut source)? {
        (XP_EPUB_OPTIONS.publish)(live);
        refresh(app);
        (access.white.commit)(live, selection, frame.0.target.orientation, replay);
        detach(app);
    }
    Some(())
}

impl Frame {
    // The caller keeps the descriptor and frame in place through detach.
    // A post-install generation change consumes the request without a draw.
    unsafe fn install(
        &mut self,
        app: &crate::app::App,
        source: &mut MaybeUninit<DisplaySource>,
    ) -> Option<bool> {
        let leaves = app.epub;
        let g = BandGeometry::current();
        let fonts = app
            .resources
            .font_owner
            .get()
            .cast::<crate::font_registry::Owner>();
        let generation = &*(*fonts).registry.generation;
        let captured = self.recorded.as_ref().generation;
        if !self.paint(g.first() as i32, g.first_rows() as i32)
            || self.inverted != (leaves.query(Query::Inverted) != 0)
            || captured != generation.load(Ordering::Acquire)
        {
            return None;
        }
        let source = source.write(DisplaySource {
            struct_size: core::mem::size_of::<DisplaySource>() as u32,
            scratch: self.strip.as_ptr(),
            capacity: (80 * g.stride) as u32,
            rows: 80,
            width: g.width as u16,
            ctx: ptr::from_mut(self).cast(),
            paint: Some(feed),
        });
        if !leaves.source(source) {
            return None;
        }
        if captured != generation.load(Ordering::Acquire) {
            detach(app);
            return Some(false);
        }
        Some(true)
    }
}

unsafe fn refresh(app: &crate::app::App) {
    (app.resources.refresh)(xp_ui::scene::Refresh::Fast as u8);
}

fn detach(app: &crate::app::App) {
    let leaves = app.epub;
    leaves.source(ptr::null_mut());
}

struct Dialog {
    frame: Option<Box<DialogFrame>>,
    saved: *mut saved::Dialog,
    selection: i32,
    orientation: u8,
}

unsafe extern "C" fn band(raw: Raw, first: i32, count: i32) -> *const u8 {
    if let Some(f) = (*raw.cast::<Dialog>()).frame.as_mut() {
        if f.0.paint(first, count) {
            return f.0.strip.as_ptr();
        }
    }
    ptr::null()
}

unsafe extern "C" fn release(raw: Raw) {
    let dialog = Box::from_raw(raw.cast::<Dialog>());
    if !dialog.saved.is_null() {
        saved::release(dialog.saved);
    }
}
unsafe extern "C" fn bytes(raw: Raw) -> usize {
    let frame = (*raw.cast::<Dialog>()).frame.as_ref();
    frame.map_or(0, |f| f.bytes())
}
unsafe extern "C" fn retire(raw: Raw) {
    (*raw.cast::<Dialog>()).frame = None;
}

/// The live orientation. The target must not lie under a recording.
#[inline(never)]
pub(super) unsafe fn orientation() -> u8 {
    let mut page = MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
    page.assume_init().glyphs.orientation
}

pub(super) unsafe fn oriented(
    target: u8,
    source: &Source,
    charge: usize,
) -> Option<Box<DialogFrame>> {
    let leaves = crate::app::app()?.epub;
    let current = orientation();
    (leaves.render_orientation)(target);
    let frame = Frame::new(source, charge);
    (leaves.render_orientation)(current);
    frame
}

unsafe extern "C" fn prepare(raw: Raw) -> bool {
    let dialog = &mut *raw.cast::<Dialog>();
    if dialog.frame.is_none() {
        dialog.frame = oriented(
            dialog.orientation,
            &Source {
                live: ptr::null_mut(),
                saved: dialog.saved.cast(),
                selection: dialog.selection as i16,
                title: false,
            },
            0,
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
        bytes: Some(bytes),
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
            selection: selection as i16,
            title: false,
        },
        0,
    );
    if dialog.frame.is_none() {
        return false;
    }
    if repeat {
        dialog.saved = saved::xp_option_copy(live);
        if dialog.saved.is_null() {
            return false;
        }
    }
    super::rows::deliver(
        Box::into_raw(dialog).cast(),
        if repeat { &REPEAT } else { &ONCE },
        visit,
        context,
        out,
    );
    true
}
