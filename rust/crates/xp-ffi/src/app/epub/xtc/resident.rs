//! The display borrows one synchronous raster. Live replay borrows the
//! published values under RenderLock. A detached replay owns its operands.
use super::super::super::{
    band_geometry::BandGeometry, render::xp_native_reader_source as source,
    render_resources::renderer::bands::xtc_status::*,
};
use super::*;
use crate::{
    app::scene,
    page_render::{direct::Target, gray},
    xtc_owner::resident::*,
};
use alloc::{boxed::Box, vec::Vec};
use xp_core::glyph::GlyphTarget;
use xp_ui::reader::status::Facts;

// Match RustXtcParser::loadResidentPage on both first paint and replay.
// Equal page bytes alone cannot identify a file replaced on the card.
unsafe fn load(book: &Xtc, index: u32, generation: &mut u32) -> *mut Resident {
    let page = xp_xtc_resident_load(book.owner, index, generation);
    if !page.is_null() {
        *generation ^= (XP_XTC_PHYSICAL.source_identity)(book.parser.as_ptr());
    }
    page
}

type Raw = *mut c_void;
type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;

#[derive(Clone, Copy)]
struct Overlay {
    value: abi::XpEpubStatus,
    facts: Facts,
    layout: XtcOverlay,
}

#[derive(Clone, Copy, Default)]
struct Page {
    index: u32,
    generation: u32,
    orientation: u8,
    overlay: Option<Overlay>,
    error: bool,
}

#[repr(C)]
pub(in crate::app::epub::xtc) struct Displayed {
    labels: [*const u8; 2],
    progress: [u8; 2],
    bare: Replay,
    path: wire::Text,
    page: Page,
}
impl Default for Displayed {
    fn default() -> Self {
        Self {
            labels: [ptr::null(); 2],
            progress: [255; 2],
            bare: replay,
            path: wire::Text::from_bytes(b""),
            page: Page::default(),
        }
    }
}

#[repr(C)]
struct Delivery {
    use_rows: Use,
    context: Raw,
    detached: Raw,
}
unsafe fn error(app: &App, mut out: Delivery) -> bool {
    let installed = scene::xp_native_simple_band_prepare(
        scene::SimpleScreen::XtcError,
        app.resources.translate(STR_PAGE_LOAD_ERROR).data,
        0,
        ptr::null(),
        ptr::null(),
        ptr::from_mut(&mut out).cast(),
    );
    if installed.is_null() {
        return false;
    }
    if out.use_rows.is_none() && out.detached.is_null() {
        (app.resources.refresh)(xp_ui::scene::Refresh::Fast as u8);
        scene::xp_native_simple_band_release(installed);
    }
    true
}

type Pass = unsafe extern "C" fn(Raw, u8);
#[repr(C)]
struct Image {
    context: Raw,
    paint: unsafe extern "C" fn(Raw, &GlyphTarget, u8) -> bool,
    transfer: unsafe extern "C" fn(Raw, Raw, Pass),
}
struct Paint<'a> {
    session: &'a Session,
    book: &'a Book,
    page: Box<Resident>,
    saved: Page,
    status: Option<Box<XtcStatus>>,
    depth: u8,
    half: bool,
    committed: bool,
}
unsafe fn pixels(page: &Resident, target: &GlyphTarget, pass: u8) -> bool {
    ptr::write_bytes(
        target.buffer,
        if pass == 0 { 255 } else { 0 },
        target.buffer_len as usize,
    );
    xp_xtc_resident_paint(page, target, pass)
}
unsafe extern "C" fn paint(raw: Raw, t: &GlyphTarget, pass: u8) -> bool {
    let p = &*raw.cast::<Paint>();
    if !pixels(&p.page, t, pass) {
        return false;
    }
    if p.committed {
        if let Some(status) = &p.status {
            xp_xtc_status_overlay(status, t);
        }
    }
    true
}
unsafe extern "C" fn transfer(raw: Raw, frame: Raw, set: Pass) {
    let app = app::app().unwrap();
    // Short mutation ends before any panel operation reenters paint().
    let p = &mut *raw.cast::<Paint>();
    if let (Some(status), Some(overlay)) = (&mut p.status, &mut p.saved.overlay) {
        (app.epub.status_facts)(&mut overlay.facts, abi::StatusPhase::XtcCommit);
        xp_xtc_status_commit(status, &overlay.facts);
        p.committed = true;
        set(frame, 255);
    }
    let p = &*raw.cast::<Paint>();
    base(app, p.depth == 2, false, p.half);
    if p.depth == 2 {
        set(frame, 1);
        operation(app, Kind::CopyLsb, 0, false);
        set(frame, 2);
        operation(app, Kind::CopyMsb, 0, false);
        operation(app, Kind::GrayDisplay, 0, false);
        set(frame, 0);
        operation(app, Kind::Cleanup, 1, false);
    }
    p.session.rendered(app, p.book, p.depth);
    p.session.publish(p.saved);
    p.session.publish_first_paint();
}

impl Session {
    unsafe fn publish(&self, page: Page) {
        let displayed = self.displayed.get();
        displayed.write(Displayed {
            path: self.path.wire(),
            page,
            ..Default::default()
        });
        source(displayed.cast(), 11);
    }
    pub(super) fn resident(
        &self,
        app: &App,
        book: &Book,
        index: u32,
        depth: u8,
        half: bool,
    ) -> Option<bool> {
        for attempt in 0..2 {
            if let Some(ok) = unsafe { self.attempt(app, book, index, depth, half) } {
                return Some(ok);
            }
            if attempt == 0 {
                unsafe { app.epub.font_release(app.resources.font_owner) };
            }
        }
        None
    }
    #[inline(never)]
    unsafe fn attempt(
        &self,
        app: &App,
        book: &Book,
        index: u32,
        depth: u8,
        half: bool,
    ) -> Option<bool> {
        let orientation = gray::snapshot()?.glyphs.orientation;
        let mut saved = Page {
            index,
            orientation,
            generation: orientation.into(),
            ..Default::default()
        };
        let page = load(&book.parser, index, &mut saved.generation);
        if page.is_null() {
            if (*Book::view(&book.parser, false).state).error.get()
                != xp_core::book_io::xtc_reader::MEMORY_ERROR
                && error(
                    app,
                    Delivery {
                        use_rows: None,
                        context: ptr::null_mut(),
                        detached: ptr::null_mut(),
                    },
                )
            {
                self.publish(Page {
                    error: true,
                    ..Default::default()
                });
                return Some(false);
            }
            return None;
        }
        let page = Box::from_raw(page);
        let mut status = None;
        if depth == 1 {
            if let Some((value, layout)) = book.layout(app, index) {
                let mut facts = Facts::default();
                status = Some(Box::from_raw(
                    NonNull::new(xp_xtc_status_prepare(&mut facts, &value, &layout))?.as_ptr(),
                ));
                saved.overlay = Some(Overlay {
                    facts,
                    value,
                    layout,
                });
            }
        }
        let mut raster = Paint {
            session: self,
            book,
            page,
            saved,
            status,
            depth,
            half,
            committed: false,
        };
        let mut image = Image {
            context: ptr::from_mut(&mut raster).cast(),
            paint,
            transfer,
        };
        source(ptr::from_mut(&mut image).cast(), 10).then_some(true)
    }
}

struct Raster {
    mask: Option<Box<FrozenStatus>>,
    page: Option<Box<Resident>>,
}
impl Raster {
    unsafe fn restore(&mut self, saved: &Page, target: &Target) -> bool {
        if let Some(overlay) = &saved.overlay {
            if self.mask.is_none() {
                let mask = xp_xtc_status_reproduce(
                    &overlay.facts,
                    &overlay.value,
                    &overlay.layout,
                    target,
                );
                if mask.is_null() {
                    return false;
                }
                self.mask = Some(Box::from_raw(mask));
            }
        }
        true
    }
    unsafe fn open(&mut self, path: &[u8], saved: &Page, changed: bool) -> bool {
        let Some(book) = Xtc::open(app::app().unwrap().resources, path) else {
            return false;
        };
        let mut generation = saved.orientation.into();
        let page = load(&book, saved.index, &mut generation);
        if page.is_null() {
            return false;
        }
        let page = Box::from_raw(page);
        if !changed && generation != saved.generation {
            return false;
        }
        self.page = Some(page);
        true
    }
    unsafe extern "C" fn paint(&self, t: &GlyphTarget) -> bool {
        if !pixels(self.page.as_ref().unwrap(), t, 0) {
            return false;
        }
        if let Some(mask) = &self.mask {
            xp_xtc_frozen_status_overlay(mask, t);
        }
        true
    }
}

#[repr(C)]
struct Live<'a> {
    raster: &'a Raster,
    draw: unsafe extern "C" fn(&Raster, &GlyphTarget) -> bool,
    use_rows: Use,
    context: Raw,
}

unsafe extern "C" fn replay(raw: Raw, use_rows: Use, context: Raw, detached: Raw, _: bool) -> bool {
    let d = &*raw.cast::<Displayed>();
    if d.page.error {
        return error(
            app::app().unwrap(),
            Delivery {
                use_rows,
                context,
                detached,
            },
        );
    }
    let Some(target) = gray::snapshot() else {
        return false;
    };
    let mut raster = Raster {
        mask: None,
        page: None,
    };
    if !detached.is_null() {
        return Detached::capture(detached, d, target, raster).is_some();
    }
    if target.glyphs.orientation != d.page.orientation
        || !raster.open(d.path.bytes().unwrap(), &d.page, false)
        || !raster.restore(&d.page, &target)
    {
        return false;
    }
    let mut live = Live {
        raster: &raster,
        draw: Raster::paint,
        use_rows,
        context,
    };
    source(ptr::from_mut(&mut live).cast(), 12)
}

struct Detached {
    path: Text,
    _title: Text,
    target: Target,
    saved: Page,
    raster: Raster,
    scratch: Vec<u8>,
    changed: bool,
}

// DetachedRows borrows this static operations table until release.
#[repr(C)]
struct Operations {
    band: unsafe extern "C" fn(&mut Detached, i32, i32) -> *const u8,
    release: unsafe extern "C" fn(*mut Detached),
    prepare: unsafe extern "C" fn(&mut Detached) -> bool,
    release_pixels: unsafe extern "C" fn(&mut Detached),
    scratch: usize,
    bytes: usize,
    all_prepared: bool,
}
#[repr(C)]
struct Adopt {
    out: Raw,
    owner: *mut Detached,
    ops: &'static Operations,
}
impl Detached {
    unsafe fn capture(
        out: Raw,
        d: &Displayed,
        mut target: Target,
        mut raster: Raster,
    ) -> Option<()> {
        let geo = BandGeometry::current();
        let t = &mut target.glyphs;
        if t.width as usize != geo.width
            || t.height as usize != geo.height
            || t.stride as usize != geo.stride
            || t.strip != 0
            || t.plane != 0
            || t.scanning != 0
        {
            return None;
        }
        t.buffer = ptr::null_mut();
        t.strip = 1;
        t.orientation = d.page.orientation;
        let path = Text::copy(d.path.bytes()?).ok()?;
        let mut saved = d.page;
        let mut title = Text::default();
        if let Some(o) = &mut saved.overlay {
            if o.value.title.len != 0 {
                title = Text::copy(o.value.title.bytes()?).ok()?;
                o.value.title = title.wire();
            }
        }
        if !raster.restore(&saved, &target) {
            return None;
        }
        let owner = stable_owner::allocate(|p: *mut Self| {
            p.write(Self {
                path,
                _title: title,
                target,
                saved,
                raster,
                scratch: Vec::new(),
                changed: false,
            })
        })?;
        static OPS: Operations = Operations {
            band: Detached::band,
            release: Detached::release,
            prepare: Detached::prepare,
            release_pixels: Detached::release_pixels,
            scratch: 0,
            bytes: 0,
            all_prepared: false,
        };
        let mut adopt = Adopt {
            out,
            owner: Box::into_raw(owner),
            ops: &OPS,
        };
        (*adopt.owner).changed = source(ptr::from_mut(&mut adopt).cast(), 13);
        Some(())
    }
    unsafe extern "C" fn prepare(&mut self) -> bool {
        if !self.scratch.is_empty() {
            return true;
        }
        if !self
            .raster
            .open(self.path.bytes(), &self.saved, self.changed)
            || !self.raster.restore(&self.saved, &self.target)
        {
            return false;
        }
        let bytes = self.target.glyphs.stride as usize * 80;
        if self.scratch.try_reserve_exact(bytes).is_err() {
            return false;
        }
        self.scratch.resize(bytes, 0);
        true
    }
    unsafe extern "C" fn band(&mut self, y: i32, rows: i32) -> *const u8 {
        let t = &mut self.target.glyphs;
        t.buffer = self.scratch.as_mut_ptr();
        t.buffer_len = (rows * t.stride) as u32;
        t.origin_y = y;
        t.rows = rows;
        assert!(self.raster.paint(t));
        t.buffer
    }
    unsafe extern "C" fn release_pixels(&mut self) {
        self.raster.mask = None;
        self.raster.page = None;
        self.scratch = Vec::new();
    }
    unsafe extern "C" fn release(raw: *mut Self) {
        drop(Box::from_raw(raw));
    }
}
