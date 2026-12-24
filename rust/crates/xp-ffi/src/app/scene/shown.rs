//! The screen on the panel, sent again from its own rows.
//!
//! A saved screenshot shows a border over it for one second. A screen that could not follow it
//! puts it back. The caller holds the render lock. The rows, the frame and its strip are borrowed
//! until the last refresh returns, and the panel is detached before they go.
use super::list::{xp_native_source_publish, Rows};
use crate::{
    app::{
        abi::{self, Resources},
        epub::{
            band_geometry::BandGeometry,
            book_owner::log,
            display::{Kind, Op, Physical, Query},
        },
        presentation_source::Source,
        resources::Buffer,
        App,
    },
    display_source::{DisplayPlaneSource, DisplaySource},
    page_render::direct::xp_native_render_target,
};
use core::{
    ffi::c_void,
    mem::{size_of, MaybeUninit},
    ptr, slice,
};
use xp_core::glyph::{GlyphTarget, Surface};
use xp_ui::scene::{Rect, Refresh};

mod saved;

type Raw = *mut c_void;
const ROWS: u16 = 80;

extern "C" {
    fn freeink_x3_abandon_band();
    /// Lend `source` to the panel in place of an update that still waits for its baseline.
    fn xp_native_screen_replace_pending(source: *mut DisplaySource) -> bool;
}

struct Frame {
    rows: *mut Rows,
    strip: Buffer,
    target: GlyphTarget,
    border: Option<Rect>,
    calls: u32,
    /// The strip still holds the first band, painted before any command reached the panel.
    first: bool,
    inverted: bool,
    installed: bool,
}

impl Frame {
    /// Reserve the strip and paint the first band. `None` leaves the panel as it is.
    #[inline(always)]
    unsafe fn prepare(app: &App, rows: *mut Rows, border: Option<Rect>) -> Option<Self> {
        let inverted = app.epub.query(Query::Inverted) != 0;
        let g = BandGeometry::current();
        let target = target();
        let t = &target;
        if t.width as usize != g.width
            || t.height as usize != g.height
            || t.stride as usize != g.stride
            || t.buffer_len as usize != g.stride * g.height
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
        let frame = Self {
            rows,
            strip,
            target,
            border,
            calls: 0,
            first: true,
            inverted,
            installed: false,
        };
        frame
            .paint(
                frame.strip.as_ptr(),
                g.first() as u16,
                g.first_rows() as u16,
            )
            .then_some(frame)
    }

    /// The panel reads the frame through `source` until this frame drops. Neither may move.
    #[inline(always)]
    unsafe fn install(
        &mut self,
        source: &mut MaybeUninit<DisplayPlaneSource>,
        lend: impl FnOnce(*mut DisplaySource) -> bool,
    ) -> bool {
        let source = source.write(DisplayPlaneSource {
            source: DisplaySource {
                struct_size: size_of::<DisplayPlaneSource>() as u32,
                ctx: ptr::from_mut(self).cast(),
                scratch: self.strip.as_ptr(),
                capacity: self.strip.len() as u32,
                rows: ROWS,
                width: self.target.width as u16,
                paint: Some(xp_screen_feed),
            },
            paint_plane: Some(xp_screen_plane),
        });
        self.installed = lend(ptr::from_mut(source).cast());
        self.installed
    }

    unsafe fn paint(&self, out: *mut u8, y: u16, rows: u16) -> bool {
        let lent = &*self.rows;
        if !(lent.paint)(lent.owner, out, y.into(), rows.into()) {
            return false;
        }
        if let Some(border) = self.border {
            self.stroke(border, out, y, rows);
        }
        true
    }

    // The rows of a page are the deeper call. Keep this target off their stack.
    #[inline(never)]
    unsafe fn stroke(&self, border: Rect, out: *mut u8, y: u16, rows: u16) {
        const WIDTH: i32 = 2;
        let len = usize::from(rows) * self.target.stride as usize;
        let band = GlyphTarget {
            buffer: out,
            buffer_len: len as u32,
            origin_y: y.into(),
            rows: rows.into(),
            strip: 1,
            ..ptr::read(&self.target)
        };
        let Some(mut surface) = Surface::new(&band, slice::from_raw_parts_mut(out, len)) else {
            return;
        };
        let [x, y, w, h] = [border.x, border.y, border.w, border.h].map(i32::from);
        for (x, y, w, h) in [
            (x, y, w, WIDTH),
            (x, y + h - WIDTH, w, WIDTH),
            (x, y, WIDTH, h),
            (x + w - WIDTH, y, WIDTH, h),
        ] {
            surface.fill(x, y, w, h, true);
        }
    }

    unsafe fn finish(&mut self, out: *mut u8, rows: u16) -> u32 {
        if self.inverted {
            let len = usize::from(rows) * self.target.stride as usize;
            for byte in slice::from_raw_parts_mut(out, len) {
                *byte = !*byte;
            }
        }
        0
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if self.installed {
            if let Some(app) = crate::app::app() {
                app.epub.source(ptr::null_mut());
            }
        }
    }
}

#[inline(never)]
unsafe fn target() -> GlyphTarget {
    let mut page = MaybeUninit::uninit();
    // Rows are pixels, so the font scan state has no meaning here.
    xp_native_render_target(page.as_mut_ptr());
    page.assume_init().glyphs
}

#[no_mangle]
unsafe extern "C" fn xp_screen_feed(raw: Raw, out: *mut u8, y: u16, rows: u16) -> u32 {
    let frame = &mut *raw.cast::<Frame>();
    let g = BandGeometry::current();
    let (first, count) = (usize::from(y), usize::from(rows));
    if out != frame.strip.as_ptr()
        || !(1..=ROWS).contains(&rows)
        || first + count > g.height
        || (if frame.first {
            first != g.first() || count != g.first_rows()
        } else {
            !frame.paint(out, y, rows)
        })
    {
        freeink_x3_abandon_band();
        return 1;
    }
    frame.first = false;
    frame.calls += 1;
    frame.finish(out, rows)
}

// Each plane of a lent screen has the same black and white rows.
#[no_mangle]
unsafe extern "C" fn xp_screen_plane(raw: Raw, out: *mut u8, y: u16, rows: u16, _: u8) -> u32 {
    let frame = &mut *raw.cast::<Frame>();
    frame.first = false;
    frame.calls += 1;
    if !frame.paint(out, y, rows) {
        return 1;
    }
    frame.finish(out, rows)
}

/// Show the border over the screen, then the screen without it. False leaves the panel as it is.
#[inline(always)]
pub(in crate::app) unsafe fn flash(
    app: &App,
    rows: *mut Rows,
    shown: *const Source,
    border: Rect,
    delay: impl FnOnce(),
) -> bool {
    let Some(mut frame) = Frame::prepare(app, rows, Some(border)) else {
        return false;
    };
    let mut source = MaybeUninit::uninit();
    if !frame.install(&mut source, |source| {
        xp_native_screen_replace_pending(source)
    }) {
        return false;
    }
    // The panel reads the frame through its own pointer, so change it through the same one.
    let frame = ptr::from_mut(&mut frame);
    refresh(app.resources, Refresh::Fast);
    delay();
    (*frame).border = None;
    (*frame).first = false;
    let mut cleanup = Op::new(Kind::Cleanup);
    cleanup.value = 1;
    app.epub.operation(&cleanup);
    refresh(app.resources, Refresh::Half);
    xp_native_source_publish(shown.cast());
    log::with_tail(
        app.epub,
        2,
        b"FBF",
        format_args!("Screenshot feedback bands={}", (*frame).calls),
        &[],
    );
    true
}

unsafe fn refresh(resources: &Resources, kind: Refresh) {
    (resources.refresh)(kind as u8);
}

struct Redraw {
    shown: *const Source,
    done: bool,
}

/// Send the screen behind `shown` again and make it the source of the panel. False if its rows,
/// its strip or the panel is refused: the old picture and source then stay.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_screen_redraw(shown: *const Source) -> bool {
    let mut redraw = Redraw { shown, done: false };
    // The replay holds an owned screen until this returns.
    ((*shown).replay)(
        (*shown).owner,
        Some(xp_screen_redraw_rows),
        ptr::from_mut(&mut redraw).cast(),
        ptr::null_mut(),
        false,
    );
    redraw.done
}

#[no_mangle]
unsafe extern "C" fn xp_screen_redraw_rows(raw: Raw, rows: *mut Rows) {
    let redraw = &mut *raw.cast::<Redraw>();
    let Some(app) = crate::app::app() else { return };
    let Some(mut frame) = Frame::prepare(app, rows, None) else {
        return;
    };
    let mut source = MaybeUninit::uninit();
    if !frame.install(&mut source, |source| app.epub.source(source)) {
        return;
    }
    refresh(app.resources, Refresh::Fast);
    xp_native_source_publish(redraw.shown.cast());
    redraw.done = true;
}
