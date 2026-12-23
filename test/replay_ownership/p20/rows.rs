//! Rust owner of the XTC page on the panel: the display feed, the rows lent to a visitor, the
//! detached rows and the error page.
//!
//! The display borrows a `Frame` until `upload` returns. A visitor borrows its rows under the
//! render lock, only for the call. Detached rows own their operands and are released once.
use super::{
    list::{xp_native_splash_adopt, Operations, Replay, Rows, Use},
    physical::{self, DisplayPlaneSource, DisplaySource, GlyphTarget, Strip},
    Detached, Displayed, Raster,
};
use core::{
    cell::Cell,
    ffi::c_void,
    mem::{size_of, MaybeUninit},
    ptr,
};
use xp_ui::{
    boot::view,
    scene::{Arena, Command, Refresh},
};

type Raw = *mut c_void;
const ROWS: u16 = 80;

/// The messages committed above the page. Both are flash strings.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Labels {
    pub(super) messages: [*const u8; 2],
    pub(super) progress: [u8; 2],
}
impl Labels {
    pub(super) const NONE: Self = Self {
        messages: [ptr::null(); 2],
        progress: [u8::MAX; 2],
    };
}

fn logical(t: &GlyphTarget) -> bool {
    let g = physical::geometry();
    t.width as usize == g.width
        && t.height as usize == g.height
        && t.stride as usize == g.stride
        && t.strip == 0
        && t.scanning == 0
        && t.plane == 0
}
fn band(target: &GlyphTarget, buffer: *mut u8, first: i32, rows: i32) -> GlyphTarget {
    GlyphTarget {
        buffer,
        buffer_len: (rows * target.stride) as u32,
        origin_y: first,
        rows,
        strip: 1,
        ..*target
    }
}

/// One page transfer. The panel reads it through the stored feed while `transfer` runs.
pub(super) struct Frame {
    page: Raw,
    target: GlyphTarget,
    strip: Option<Strip>,
    pass: Cell<u8>,
    /// The strip still holds the first band, painted before any command reached the panel.
    first: Cell<bool>,
    inverted: bool,
}
impl Frame {
    unsafe fn paint(&self, out: *mut u8, y: u16, rows: u16, pass: u8) -> bool {
        super::paint(
            self.page,
            &band(&self.target, out, y.into(), rows.into()),
            pass,
        )
    }
    unsafe fn invert(&self, out: *mut u8, rows: u16) {
        if self.inverted {
            let bytes = usize::from(rows) * self.target.stride as usize;
            for byte in core::slice::from_raw_parts_mut(out, bytes) {
                *byte = !*byte;
            }
        }
    }
    fn scratch(&self) -> *mut u8 {
        self.strip.as_ref().map_or(ptr::null_mut(), Strip::as_ptr)
    }
    unsafe fn install(&mut self, source: &mut MaybeUninit<DisplayPlaneSource>) -> bool {
        let g = physical::geometry();
        let capacity = g.stride * usize::from(ROWS);
        if !logical(&self.target) || self.target.buffer_len as usize != g.stride * g.height {
            return false;
        }
        self.strip = Strip::new(capacity);
        if self.strip.is_none()
            || !self.paint(self.scratch(), g.first() as u16, g.first_rows() as u16, 0)
        {
            return false;
        }
        let source = source.write(DisplayPlaneSource {
            source: DisplaySource {
                struct_size: size_of::<DisplayPlaneSource>() as u32,
                ctx: ptr::from_ref(self).cast_mut().cast(),
                scratch: self.scratch(),
                capacity: capacity as u32,
                rows: ROWS,
                width: g.width as u16,
                paint: Some(feed),
            },
            paint_plane: Some(plane),
        });
        physical::install(ptr::from_mut(source).cast())
    }
    /// Choose the plane of the next upload. An X4 panel can read the same first band again.
    pub(super) fn pass(&self, next: u8) {
        if self.pass.replace(next) != next && physical::geometry().width == 800 {
            self.first.set(false);
        }
    }
    /// The status bar was committed after the first band was painted.
    pub(super) fn repaint(&self) {
        self.first.set(false);
    }
}

/// Install the feed, run the panel operations, then detach it. `page` outlives the call.
#[inline(never)]
pub(super) unsafe fn upload(page: Raw, transfer: unsafe fn(Raw, &Frame)) -> bool {
    let mut frame = Frame {
        page,
        target: physical::target(),
        strip: None,
        pass: Cell::new(0),
        first: Cell::new(true),
        inverted: physical::inverted(),
    };
    let mut source = MaybeUninit::uninit();
    if !frame.install(&mut source) {
        physical::refused();
        return false;
    }
    transfer(page, &frame);
    physical::detach();
    true
}
#[export_name = "xp_xtc_feed"]
unsafe extern "C" fn feed(raw: Raw, out: *mut u8, y: u16, rows: u16) -> u32 {
    let f = &*raw.cast::<Frame>();
    let g = physical::geometry();
    let (first, count) = (usize::from(y), usize::from(rows));
    if out != f.scratch()
        || !(1..=ROWS).contains(&rows)
        || first + count > g.height
        || (if f.first.get() {
            first != g.first() || count != g.first_rows()
        } else {
            !f.paint(out, y, rows, f.pass.get())
        })
    {
        physical::abandon();
        return 1;
    }
    f.first.set(false);
    f.invert(out, rows);
    0
}
#[export_name = "xp_xtc_plane"]
unsafe extern "C" fn plane(raw: Raw, out: *mut u8, y: u16, rows: u16, plane: u8) -> u32 {
    let f = &*raw.cast::<Frame>();
    f.first.set(false);
    if !f.paint(out, y, rows, plane) {
        return 1;
    }
    f.invert(out, rows);
    0
}

/// Publish a completed page. The renderer keeps the address until the next screen or `forget`.
pub(super) unsafe fn publish(page: *mut Displayed) {
    physical::publish(page.cast(), replay);
}
#[export_name = "xp_xtc_replay"]
unsafe extern "C" fn replay(raw: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    let labels = (*raw.cast::<Displayed>()).labels;
    let root: (Raw, Replay) = (raw, replay);
    physical::actions(
        root,
        super::replay,
        &labels,
        remember,
        visit,
        context,
        out,
        repeat,
    )
}
unsafe extern "C" fn remember(raw: Raw, labels: &Labels) -> bool {
    (*raw.cast::<Displayed>()).labels = *labels;
    true
}

/// The heap block of the native list frame. Keep its size: the same request must be refused.
#[cfg(target_pointer_width = "32")]
const LENT: usize = 248;
#[cfg(not(target_pointer_width = "32"))]
const LENT: usize = 512;
#[repr(C)]
struct Page<'a> {
    raster: &'a Raster,
    target: GlyphTarget,
}
#[repr(C)]
struct Lent<'a> {
    page: Page<'a>,
    reserved: [MaybeUninit<u8>; LENT - size_of::<Page>()],
}
const _: () = assert!(size_of::<Lent>() == LENT);

/// Lend the reopened page for one call. The strip is not read, but the native path needs it.
#[inline(never)]
pub(super) unsafe fn lend(raster: &Raster, visit: Use, context: Raw) -> bool {
    let Some(mut slot) = super::stable_owner::allocate::<MaybeUninit<Lent>>(|p| {
        p.write(MaybeUninit::uninit());
    }) else {
        return false;
    };
    let page = ptr::addr_of_mut!((*slot.as_mut_ptr()).page);
    page.write(Page {
        raster,
        target: physical::target(),
    });
    if !logical(&(*page).target) {
        return false;
    }
    let g = physical::geometry();
    let (Some(_strip), Some(visit)) = (Strip::new(g.stride * usize::from(ROWS)), visit) else {
        return false;
    };
    let mut rows = Rows {
        owner: page.cast(),
        paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    true
}
#[export_name = "xp_xtc_paint"]
unsafe extern "C" fn paint(raw: Raw, out: *mut u8, first: i32, rows: i32) -> bool {
    let page = &*raw.cast::<Page>();
    let height = page.target.height;
    if out.is_null() || first < 0 || rows <= 0 || rows > height || first > height - rows {
        return false;
    }
    page.raster.paint(&band(&page.target, out, first, rows))
}

static PAGE: Operations = Operations {
    band: detached_band,
    release: detached_release,
    prepare: Some(detached_prepare),
    release_pixels: Some(detached_release_pixels),
    scratch: None,
    bytes: None,
    all_prepared: false,
};
/// Give the operands to `out`. The result tells if a later file may replace the page.
pub(super) unsafe fn adopt(out: Raw, owner: *mut Detached) -> bool {
    xp_native_splash_adopt(out, owner.cast(), &PAGE);
    physical::allows_changed_source(out)
}
#[export_name = "xp_xtc_band"]
unsafe extern "C" fn detached_band(raw: Raw, first: i32, rows: i32) -> *const u8 {
    (*raw.cast::<Detached>()).band(first, rows)
}
#[export_name = "xp_xtc_prepare"]
unsafe extern "C" fn detached_prepare(raw: Raw) -> bool {
    (*raw.cast::<Detached>()).prepare()
}
#[export_name = "xp_xtc_release_pixels"]
unsafe extern "C" fn detached_release_pixels(raw: Raw) {
    (*raw.cast::<Detached>()).release_pixels()
}
#[export_name = "xp_xtc_release"]
unsafe extern "C" fn detached_release(raw: Raw) {
    Detached::release(raw.cast())
}

/// The boot view that holds one centered line for a page that cannot be read.
const PAGE_ERROR: u8 = 6;
/// Show the error page, or deliver its rows to a visitor or to `out`.
#[inline(never)]
pub(super) unsafe fn error(visit: Use, context: Raw, out: Raw) -> bool {
    let label = physical::label();
    let mut layout = view::Layout {
        view: PAGE_ERROR,
        refresh: Refresh::Fast as u8,
        ..Default::default()
    };
    physical::error_layout(&mut layout);
    let mut commands = [Command::default(); 2];
    let Ok(mut arena) = Arena::new(&mut commands, &mut [], &mut []) else {
        return false;
    };
    let mut width = |_, font, style| physical::text_width(label, font, style);
    if view::view(&mut arena, &layout, &mut width).is_err() {
        return false;
    }
    let Ok(scene) = arena.finish(Refresh::Fast, 1) else {
        return false;
    };
    if visit.is_some() || !out.is_null() {
        physical::list_deliver(&scene, label, visit, context, out)
    } else {
        physical::list_present(&scene, label)
    }
}
