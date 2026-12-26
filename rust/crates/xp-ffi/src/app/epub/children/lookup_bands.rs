#![allow(unsafe_code)]
//! Freeze the lookup's borrowed Page and its popup before the synchronous FAST refresh.
extern crate alloc;

use super::lookup_view::Drawing;
use crate::{
    app::{
        abi,
        epub::{
            abi::XpEpubLeaves,
            render_resources::physical::{Kind, Op, Physical, Query},
        },
        resources::Buffer,
    },
    display_source::DisplaySource,
    font_runtime::{screen::PixelCheck, FontReadLease},
    page_render::{
        gray,
        images::resident::{Placement, ResidentImage},
    },
};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr, slice};
use xp_ui::{
    dictionary::popup,
    scene::{Arena, Refresh},
};

const ROWS: usize = 80;

#[repr(C)]
struct MaskByte {
    offset: u16,
    white: u8,
    black: u8,
}

#[derive(Default)]
enum Overlay {
    #[default]
    Empty,
    Recorded(alloc::boxed::Box<crate::ui_plan::Plan>),
}

impl Overlay {
    unsafe fn prepare(
        resources: &abi::Resources,
        paint: impl FnOnce() -> Result<(), xp_ui::scene::Error>,
    ) -> Self {
        use crate::ui_plan::{xp_ui_plan_create, xp_ui_plan_ready};
        extern "C" {
            fn xp_native_dictionary_record_begin(storage: *mut usize, plan: *mut c_void);
            fn xp_native_dictionary_record_end(storage: *mut usize);
        }
        let geometry = crate::app::epub::band_geometry::BandGeometry::current();
        // Reserve the native page metadata and the C++ recording scope before building the decoration.
        let budget = 24576 - gray::PLAN_BYTES - 8 - 4 * size_of::<usize>();
        let plan = xp_ui_plan_create(geometry.width as u16, geometry.height as u16, budget);
        // Keep the page usable even if the decoration cannot be recorded.
        if plan.is_null() {
            return Self::Empty;
        }
        let mut owner = alloc::boxed::Box::from_raw(plan);
        let fonts = resources.font_owner.get().cast();
        let metrics = crate::ui_plan::files::xp_font_files_begin(fonts);
        let pin = if metrics {
            None
        } else if let Some(pin) = PixelCheck::begin(fonts) {
            Some(pin)
        } else {
            return Self::Empty;
        };
        let mut storage = core::mem::MaybeUninit::<[usize; 4]>::uninit();
        xp_native_dictionary_record_begin(
            storage.as_mut_ptr().cast(),
            ptr::from_mut(&mut *owner).cast(),
        );
        let result = paint();
        xp_native_dictionary_record_end(storage.as_mut_ptr().cast());
        if result.is_err() || !xp_ui_plan_ready(&owner) {
            if metrics {
                crate::ui_plan::files::xp_font_files_cancel(fonts);
            }
            return Self::Empty;
        }
        let ready = match pin {
            Some(check) => check.finish().is_some(),
            None => crate::ui_plan::files::bind(fonts, &mut owner, true, &mut false),
        };
        if ready {
            Self::Recorded(owner)
        } else {
            Self::Empty
        }
    }

    unsafe fn raster(&self, buf: *mut u8, first: usize, rows: usize) -> bool {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let Some(mut target) = gray::snapshot() else {
            return false;
        };
        target.glyphs.buffer = buf;
        target.glyphs.buffer_len = (rows * panel_geometry.stride) as u32;
        target.glyphs.origin_y = first as i32;
        target.glyphs.rows = rows as i32;
        target.glyphs.strip = 1;
        self.replay(&target.glyphs)
    }

    unsafe fn replay(&self, target: &xp_core::glyph::GlyphTarget) -> bool {
        match self {
            Self::Empty => true,
            Self::Recorded(plan) => crate::ui_plan::xp_ui_plan_replay(plan, target),
        }
    }
}

struct Frame<'a> {
    leaves: &'a XpEpubLeaves,
    body: Option<gray::OwnedGlyphs>,
    shared: Option<crate::app::epub::render_resources::renderer::SharedBody>,
    images: Vec<ResidentImage>,
    header: Option<&'a mut definition_bands::Header>,
    popup: Overlay,
    body_clip: Option<[usize; 4]>,
    scratch: *mut u8,
    first_band: bool,
    wire_inverted: bool,
}

// Release the strip binding before entering a buffered fallback.
fn with_band<T>(
    leaves: &XpEpubLeaves,
    pixels: *mut u8,
    first: usize,
    rows: usize,
    draw: impl FnOnce() -> T,
) -> T {
    let mut op = Op::new(Kind::StripBegin);
    op.y = first as u16;
    op.rows = rows as u16;
    op.buffer = pixels;
    leaves.operation(&op);
    let result = draw();
    leaves.operation(&Op::new(Kind::StripEnd));
    result
}

extern "C" {
    fn xp_native_dictionary_labels_prepare() -> *mut c_void;
    fn xp_native_dictionary_labels_next(labels: *mut c_void) -> bool;
    fn xp_native_dictionary_labels_finish(labels: *mut c_void) -> bool;
}

struct Labels(ptr::NonNull<c_void>);

impl Labels {
    unsafe fn prepare() -> Option<Self> {
        ptr::NonNull::new(xp_native_dictionary_labels_prepare()).map(Self)
    }
    unsafe fn next(&self) -> Option<()> {
        xp_native_dictionary_labels_next(self.0.as_ptr()).then_some(())
    }
    unsafe fn finish(self) -> Option<()> {
        let owner = core::mem::ManuallyDrop::new(self);
        xp_native_dictionary_labels_finish(owner.0.as_ptr()).then_some(())
    }
}

impl Drop for Labels {
    fn drop(&mut self) {
        unsafe { xp_native_dictionary_labels_finish(self.0.as_ptr()) };
    }
}

fn clip_body(bytes: &mut [u8], clip: Option<[usize; 4]>, first: usize) {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    if let Some([left, top, right, bottom]) = clip {
        for (i, row) in bytes.chunks_exact_mut(panel_geometry.stride).enumerate() {
            if !(top..bottom).contains(&(first + i)) || left >= right {
                row.fill(255);
            } else {
                row[..left / 8].fill(255);
                row[right.div_ceil(8)..].fill(255);
                if left % 8 != 0 {
                    row[left / 8] |= 255 << (8 - left % 8);
                }
                if right % 8 != 0 {
                    row[right / 8] |= 255 >> (right % 8);
                }
            }
        }
    }
}

impl Frame<'_> {
    // A dictionary page uses ordinary BW image paint with dithering disabled.
    unsafe fn prepare_page(
        &mut self,
        resources: &'static abi::Resources,
        bytes: &[u8],
        font: i32,
        x: i32,
        y: i32,
    ) -> Option<()> {
        self.shared = crate::app::epub::render_resources::renderer::SharedBody::borrow(
            bytes,
            font,
            x,
            y,
            gray::snapshot()?.glyphs.orientation,
        );
        if self.shared.is_some() {
            return Some(());
        }
        if xp_core::page::Page::open(bytes)
            .ok()?
            .image_bounds()
            .ok()?
            .is_some()
        {
            let placements = Placement::read_page(bytes, x, y).ok()?;
            self.images =
                ResidentImage::load_overlay(&placements, xp_core::crc32(bytes), false).ok()?;
        }
        self.body = Some(gray::OwnedGlyphs::prepare(
            resources,
            bytes,
            font,
            x,
            y,
            resources.font_owner.get().cast(),
            self.images.len(),
        )?);
        Some(())
    }

    unsafe fn raster_body(&mut self, buf: *mut u8, first: usize, rows: usize) -> bool {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let n = rows * panel_geometry.stride;
        buf.write_bytes(255, n);
        if let Some(header) = &self.header {
            header.paint(buf, first, rows);
        }
        if let Some(shared) = &self.shared {
            if !with_band(self.leaves, buf, first, rows, || {
                gray::snapshot().is_some_and(|target| shared.paint(&target))
            }) {
                return false;
            }
        } else if let Some(body) = &mut self.body {
            if !with_band(self.leaves, buf, first, rows, || {
                let Some(target) = gray::snapshot() else {
                    return false;
                };
                if self.images.is_empty() {
                    body.paint(&target.glyphs);
                    return true;
                }
                body.paint_images(&target, self.images.len(), |i| {
                    self.images[i].paint(&target, false)
                })
            }) {
                return false;
            }
        }
        clip_body(slice::from_raw_parts_mut(buf, n), self.body_clip, first);
        true
    }

    unsafe fn raster(&mut self, buf: *mut u8, first: usize, rows: usize) -> bool {
        if !self.raster_body(buf, first, rows) {
            return false;
        }
        if matches!(self.popup, Overlay::Empty) {
            return true;
        }
        self.popup.raster(buf, first, rows)
    }

    unsafe extern "C" fn feed(raw: *mut c_void, buf: *mut u8, first: u16, rows: u16) -> u32 {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let f = &mut *raw.cast::<Self>();
        let (first, rows) = (first as usize, rows as usize);
        if buf != f.scratch
            || first >= panel_geometry.height
            || first % ROWS != 0
            || rows != ROWS.min(panel_geometry.height - first)
            || (f.first_band && first != panel_geometry.first())
            || (!f.first_band && !f.raster(buf, first, rows))
        {
            crate::app::epub::render_resources::renderer::source_lost()
        }
        f.first_band = false;
        if f.wire_inverted {
            for byte in slice::from_raw_parts_mut(buf, rows * panel_geometry.stride) {
                *byte = !*byte;
            }
        }
        0
    }
}

unsafe fn capture_highlight(
    leaves: &XpEpubLeaves,
    masks: &mut [Vec<MaskByte>; 7],
    mut paint: impl FnMut() -> Result<(), xp_ui::scene::Error>,
    scratch: &Buffer,
    resources: &'static abi::Resources,
) -> Option<()> {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let light = Buffer::allocate(resources, abi::MEMORY_DEFAULT, panel_geometry.stride * ROWS)?;
    let labels = Labels::prepare()?;
    scratch
        .as_ptr()
        .write_bytes(255, panel_geometry.stride * ROWS);
    with_band(leaves, scratch.as_ptr(), 0, ROWS, &mut paint).ok()?;
    for (band, mask) in masks
        .iter_mut()
        .take(panel_geometry.height.div_ceil(ROWS))
        .enumerate()
    {
        let first = band * ROWS;
        let rows = (panel_geometry.height - first).min(ROWS);
        let count = rows * panel_geometry.stride;
        let (hi, lo) = (light.as_ptr(), scratch.as_ptr());
        for (ptr, bg) in [(hi, 255u8), (lo, 0u8)] {
            labels.next()?;
            ptr.write_bytes(bg, count);
            with_band(leaves, ptr, first, rows, &mut paint).ok()?;
        }
        let pairs = || {
            slice::from_raw_parts(hi, count)
                .iter()
                .copied()
                .zip(slice::from_raw_parts(lo, count).iter().copied())
                .enumerate()
                .filter(|(_, p)| *p != (255, 0))
        };
        let n = pairs().count();
        if n > 8192 / core::mem::size_of::<MaskByte>() {
            return None;
        }
        mask.try_reserve_exact(n).ok()?;
        mask.extend(pairs().map(|(i, (white, black))| MaskByte {
            offset: i as u16,
            white,
            black,
        }));
    }
    labels.finish()
}

#[inline(never)]
unsafe fn refused(leaves: &XpEpubLeaves, msg: &'static [u8]) -> Option<()> {
    leaves.log_line(0, abi::Text::from_bytes(b"DIC"), abi::Text::from_bytes(msg));
    None
}

use crate::app::epub::render_resources::PageFontScan as Scan;

#[inline(never)]
pub(super) unsafe fn present(
    drawing: &mut Drawing<'_>,
    resources: &'static abi::Resources,
    visible: bool,
) -> Option<()> {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let leaves = drawing.leaves;
    if leaves.query(Query::UsesBandPath) == 0 || leaves.query(Query::IsBw) == 0 {
        return None;
    }
    let Some(scratch) =
        Buffer::allocate(resources, abi::MEMORY_DEFAULT, panel_geometry.stride * ROWS)
    else {
        return refused(leaves, b"Band refusal: scratch");
    };
    let mut frame = Frame {
        leaves,
        body: None,
        shared: None,
        images: Vec::new(),
        header: None,
        body_clip: None,
        popup: Default::default(),
        scratch: scratch.as_ptr(),
        first_band: true,
        wire_inverted: leaves.query(Query::Inverted) != 0,
    };
    let [x, y] = drawing.owner.margins;
    let page = (&*drawing.owner.page.get())
        .as_ref()
        .map(|p| p.borrow().arena());
    if visible {
        let storage = drawing.owner.frame.get();
        (leaves.child_selection_physical.dictionary_popup_layout)(ptr::addr_of_mut!(
            (*storage).popup
        ));
        frame.popup = Overlay::prepare(resources, || {
            let mut arena = Arena::new(&mut (*storage).commands, &mut [], &mut [])?;
            popup::view(
                &(*storage).popup,
                drawing
                    .message
                    .bytes()
                    .ok_or(xp_ui::scene::Error::Invalid)?,
                drawing,
                &mut arena,
            )?;
            drawing.paint(arena.finish(Refresh::Fast, 1)?.commands)
        });
    }
    let _scan = Scan::reader(
        leaves,
        resources,
        page.map(|b| (b, drawing.owner.font, x, y)),
    )?;
    let owner = resources.font_owner.get().cast();
    let pixels = PixelCheck::begin(owner)?;
    let Some(lease) = FontReadLease::acquire(owner) else {
        return refused(leaves, b"Band refusal: font writer");
    };
    if let Some(page) = &*drawing.owner.page.get() {
        let view = page.borrow();
        let [x, y] = drawing.owner.margins;
        frame.prepare_page(resources, view.arena(), drawing.owner.font, x, y)?;
    }
    pixels.finish()?;
    let _pin = lease.into_presentation();
    transfer(
        &mut frame,
        &scratch,
        b"Band refusal: source-install (lookup)",
        || (resources.refresh)(Refresh::Fast as u8),
    )?;
    redraw::publish_lookup(drawing, visible);
    Some(())
}

// Once a highlight is dismissed, stock restores its byte-aligned rectangle. A highlight
// with ink outside that rectangle needs the buffered history for the rest of the visit.
#[inline(never)]
pub(super) unsafe fn footnote(
    resources: &'static abi::Resources,
    leaves: &XpEpubLeaves,
    page: &[u8],
    font: i32,
    [x, y]: [i32; 2],
    mut highlight: impl FnMut() -> Result<xp_ui::scene::Rect, xp_ui::scene::Error>,
    hints: impl Fn(),
) -> Option<()> {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    if leaves.query(Query::IsBw) == 0 {
        return None;
    }
    let scratch = Buffer::allocate(resources, abi::MEMORY_DEFAULT, panel_geometry.stride * ROWS)?;
    let mut frame = Frame {
        leaves,
        body: None,
        shared: None,
        images: Vec::new(),
        header: None,
        body_clip: None,
        popup: Default::default(),
        scratch: scratch.as_ptr(),
        first_band: true,
        wire_inverted: leaves.query(Query::Inverted) != 0,
    };
    let pixels = PixelCheck::begin(resources.font_owner.get().cast())?;
    let mut bounds = xp_ui::scene::Rect::default();
    let mut highlight_ink = Default::default();
    capture_highlight(
        leaves,
        &mut highlight_ink,
        || {
            bounds = highlight()?;
            Ok(())
        },
        &scratch,
        resources,
    )?;
    let [left, top, right, bottom] =
        selection_bands::physical_clip(bounds, gray::snapshot()?.glyphs.orientation)?;
    let first_byte = left / 8;
    let end_byte = right.div_ceil(8);
    let would_store = (bottom - top) * (end_byte - first_byte) <= 4096;
    pixels.finish()?;
    frame.popup = Overlay::prepare(resources, || {
        highlight()?;
        hints();
        Ok(())
    });
    let scan = Scan::reader(leaves, resources, Some((page, font, x, y)))?;
    let pixels = PixelCheck::begin(resources.font_owner.get().cast())?;
    let lease = FontReadLease::acquire(resources.font_owner.get().cast())?;
    frame.prepare_page(resources, page, font, x, y)?;
    pixels.finish()?;
    // The page owns its pixels. Release the scan before allocating the transfer buffer.
    drop(lease);
    drop(scan);
    if would_store {
        for (band, ink) in highlight_ink
            .iter()
            .take(panel_geometry.height.div_ceil(ROWS))
            .enumerate()
        {
            let first = band * ROWS;
            let outside = |m: &&MaskByte| {
                let row = first + usize::from(m.offset) / panel_geometry.stride;
                let col = usize::from(m.offset) % panel_geometry.stride;
                !(top..bottom).contains(&row) || !(first_byte..end_byte).contains(&col)
            };
            let mut spill = ink.iter().filter(outside).peekable();
            if spill.peek().is_none() {
                continue;
            }
            if !frame.raster_body(
                scratch.as_ptr(),
                first,
                ROWS.min(panel_geometry.height - first),
            ) {
                return None;
            }
            if spill.any(|m| {
                let before = *scratch.as_ptr().add(usize::from(m.offset));
                (before & m.white) | (!before & m.black) != before
            }) {
                return refused(leaves, b"Band refusal: footnote ink outside saved region");
            }
        }
    }
    drop(highlight_ink);
    transfer(
        &mut frame,
        &scratch,
        b"Band refusal: footnote source",
        || (resources.refresh)(Refresh::Fast as u8),
    )?;
    leaves.log_line(
        0,
        abi::Text::from_bytes(b"FBF"),
        abi::Text::from_bytes(b"Footnote bands complete"),
    );
    Some(())
}

#[inline(never)]
unsafe fn transfer(
    frame: &mut Frame<'_>,
    scratch: &Buffer,
    install_refusal: &'static [u8],
    commit: impl FnOnce(),
) -> Option<()> {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let last = panel_geometry.first();
    if !frame.raster(scratch.as_ptr(), last, panel_geometry.first_rows()) {
        return refused(frame.leaves, b"Band refusal: lookup band");
    }
    let mut source = DisplaySource {
        struct_size: core::mem::size_of::<DisplaySource>() as u32,
        ctx: ptr::from_mut(frame).cast(),
        scratch: scratch.as_ptr(),
        capacity: (panel_geometry.stride * ROWS) as u32,
        rows: ROWS as u16,
        width: panel_geometry.width as u16,
        paint: Some(Frame::feed),
    };
    if !frame.leaves.source(&mut source) {
        return refused(frame.leaves, install_refusal);
    }
    if let Some(header) = &mut frame.header {
        header.sample(frame.leaves, scratch);
        if !frame.raster(scratch.as_ptr(), last, panel_geometry.first_rows()) {
            crate::app::epub::render_resources::renderer::source_lost();
        }
    }
    commit();
    if !frame.leaves.source(ptr::null_mut()) {
        crate::app::epub::render_resources::renderer::source_lost();
    }
    Some(())
}

#[path = "selection_bands.rs"]
mod selection_bands;

#[path = "definition_bands.rs"]
pub(super) mod definition_bands;

#[path = "publication.rs"]
mod publication;
#[path = "publication_physical.rs"]
mod publication_physical;
#[path = "dictionary_redraw.rs"]
mod redraw;
#[cfg(target_os = "none")]
pub(in crate::app::epub) use publication::{forget_options, submit, Loan};
#[cfg(target_os = "none")]
pub(super) use redraw::present_selection;
pub(super) use redraw::publish_footnote;
