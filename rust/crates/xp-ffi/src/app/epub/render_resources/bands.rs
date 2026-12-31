//! Resident presentation borrowed by the SDK until synchronous detach.
extern crate alloc;
use super::*;
use crate::{
    app::resources::Buffer as Allocation,
    display_source::{DisplayPlaneSource, DisplaySource},
    page_render::gray,
};
use core::{
    cell::{Cell, RefCell},
    ffi::c_void,
    mem::MaybeUninit,
    ptr, slice,
};

use crate::page_render::images::resident::{history, LoadError, Placement, ResidentImage};

const ROWS: usize = 80;

struct Status {
    mask: Allocation,
    orientation: u8,
    black: Option<Allocation>,
    target: crate::page_render::direct::Target,
    left: u8,
    stride: u8,
    first: u16,
    end: u16,
}
impl Status {
    fn region(&self) -> (usize, usize, usize, usize) {
        (
            self.left.into(),
            self.stride.into(),
            self.first.into(),
            self.end.into(),
        )
    }

    #[inline(never)]
    fn prepare_target<P: physical::Physical, C: Context>(
        turn: &BandTurn<'_, '_, P, C>,
    ) -> Option<()> {
        let call = turn.call;
        let top = usize::try_from(call.frame.owner.frame.page().status_top).ok()?;
        turn.status
            .replace(Some(Self::new(call.resources, top, usize::MAX)?));
        Some(())
    }

    #[inline(never)]
    fn new(
        resources: &'static crate::app::abi::Resources,
        top: usize,
        bottom: usize,
    ) -> Option<Self> {
        Self::from_target(resources, top, bottom, unsafe { gray::snapshot()? })
    }

    fn from_target(
        resources: &'static crate::app::abi::Resources,
        top: usize,
        bottom: usize,
        mut target: crate::page_render::direct::Target,
    ) -> Option<Self> {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        if target.fonts != unsafe { resources.font_owner.get() }.cast() {
            return None;
        }
        let t = &mut target.glyphs;
        let orientation = t.orientation;
        let (width, height) = if orientation & 1 == 0 {
            (panel_geometry.height, panel_geometry.width)
        } else {
            (panel_geometry.width, panel_geometry.height)
        };
        let top = top.min(height);
        let bottom = bottom.min(height);
        let rows = bottom.checked_sub(top)?;
        let logical_stride = width / 8;
        let logical_bytes = rows * logical_stride;
        if logical_bytes > (panel_geometry.stride * ROWS) {
            return None;
        }
        let (left, right, first, end) = match orientation {
            0 => (top, bottom, 0, panel_geometry.height),
            1 => (0, panel_geometry.width, height - bottom, height - top),
            2 => (
                panel_geometry.width - bottom,
                panel_geometry.width - top,
                0,
                panel_geometry.height,
            ),
            _ => (0, panel_geometry.width, top, bottom),
        };
        let left = left / 8;
        let stride = right.div_ceil(8) - left;
        let bytes = stride * (end - first);
        if bytes > (panel_geometry.stride * ROWS) {
            return None;
        }
        // Keep logical paint storage separate from the already validated first body band.
        let mask = Allocation::allocate(
            resources,
            abi::MEMORY_DEFAULT,
            (bytes + logical_bytes).max(1),
        )?;
        t.buffer = unsafe { mask.as_ptr().add(bytes) };
        t.buffer_len = logical_bytes as u32;
        t.width = width as i32;
        t.height = height as i32;
        t.stride = logical_stride as i32;
        t.origin_y = top as i32;
        t.rows = rows as i32;
        t.orientation = 3;
        t.strip = 1;
        if !t.valid() {
            return None;
        }
        Some(Self {
            mask,
            orientation,
            black: None,
            target,
            left: left as u8,
            stride: stride as u8,
            first: first as u16,
            end: end as u16,
        })
    }

    unsafe fn freeze<C: Context>(&mut self, context: &C, sample: &C::BandStatus) {
        self.capture(|target| context.paint_sample(sample, target));
    }

    #[inline(never)]
    unsafe fn capture_page(
        &mut self,
        resources: &'static abi::Resources,
        receipt: &super::super::PageReceipt,
        sample: &crate::app::epub::render::BandStatus,
        painter: &Option<crate::app::epub::status_paint::prepared::Prepared>,
        images: &[ResidentImage],
        body: &Option<gray::OwnedGlyphs>,
    ) -> bool {
        let bottom = images
            .iter()
            .map(|image| image.bottom)
            .max()
            .unwrap_or(0)
            .max(body.as_ref().map_or(0, gray::OwnedGlyphs::bottom));
        if bottom.max(sample.highlights.bottom()) > receipt.status_top.into() {
            let (_, stride, first, end) = self.region();
            self.black = Allocation::allocate(
                resources,
                abi::MEMORY_DEFAULT,
                (stride * (end - first)).max(1),
            );
            if self.black.is_none() {
                return false;
            }
        }
        self.capture(|target| {
            if let Some(painter) = painter {
                painter.paint(&sample.facts, &target.glyphs);
            }
        });
        self.fingerprint() == receipt.status_crc
    }

    unsafe fn capture(&mut self, mut paint: impl FnMut(&mut crate::page_render::direct::Target)) {
        for black in [false, true] {
            let dst = if black {
                let Some(layer) = &self.black else {
                    break;
                };
                layer.as_ptr()
            } else {
                self.mask.as_ptr()
            };
            let background = if black { 0 } else { 255 };
            self.target
                .glyphs
                .buffer
                .write_bytes(background, self.target.glyphs.buffer_len as usize);
            paint(&mut self.target);
            // SAFETY: the logical paint buffer follows the native mask. The
            // optional black mask has its own allocation. Paint has returned.
            self.pack(dst, black);
        }
    }

    /// # Safety
    /// The painted bytes must be initialized. The destination must be a
    /// disjoint, writable mask covering the native region for this pass.
    #[optimize(speed)]
    unsafe fn pack(&self, dst: *mut u8, black: bool) {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let t = &self.target.glyphs;
        let logical = slice::from_raw_parts(t.buffer, t.buffer_len as usize);
        let logical_stride = t.stride as usize;
        let top = t.origin_y as usize;
        let orientation = self.orientation;
        let (left, row_bytes, first, end) = self.region();
        let len = row_bytes * (end - first);
        // The allocation can be fresh. Initialize it before borrowing bytes.
        dst.write_bytes(if black { 0 } else { 255 }, len);
        let native = slice::from_raw_parts_mut(dst, len);
        for (index, &byte) in logical.iter().enumerate() {
            let bits = if black { byte } else { !byte };
            if bits == 0 {
                continue;
            }
            let y = top + index / logical_stride;
            for bit in 0..8 {
                if bits & (0x80 >> bit) == 0 {
                    continue;
                }
                let x = (index % logical_stride) * 8 + bit;
                let (px, py) = match orientation {
                    0 => (y, panel_geometry.height - 1 - x),
                    1 => (panel_geometry.width - 1 - x, panel_geometry.height - 1 - y),
                    2 => (panel_geometry.width - 1 - y, x),
                    _ => (x, y),
                };
                let dst = &mut native[(py - first) * row_bytes + px / 8 - left];
                let bit = 0x80 >> (px & 7);
                if black {
                    *dst |= bit
                } else {
                    *dst &= !bit
                }
            }
        }
    }
    fn fingerprint(&self) -> u32 {
        let (_, stride, first, end) = self.region();
        let bytes = stride * (end - first);
        let digest = |mask: &Allocation| {
            xp_core::crc32(unsafe { slice::from_raw_parts(mask.as_ptr(), bytes) })
        };
        digest(&self.mask)
            ^ self
                .black
                .as_ref()
                .map_or(0, |mask| digest(mask).rotate_left(1))
    }

    #[optimize(speed)]
    fn overlay(&self, band: &mut [u8], y: usize, rows: usize) {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let (left, row_bytes, first, end) = self.region();
        for row in first.max(y)..end.min(y + rows) {
            let offset = (row - y) * panel_geometry.stride + left;
            let mask = unsafe {
                slice::from_raw_parts(self.mask.as_ptr().add((row - first) * row_bytes), row_bytes)
            };
            let pixels = &mut band[offset..offset + row_bytes];
            if let Some(layer) = &self.black {
                let black = unsafe {
                    slice::from_raw_parts(layer.as_ptr().add((row - first) * row_bytes), row_bytes)
                };
                for ((dst, white), black) in pixels.iter_mut().zip(mask).zip(black) {
                    *dst = (*dst & white) | black;
                }
            } else {
                for (dst, src) in pixels.iter_mut().zip(mask) {
                    *dst &= src;
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Body<'a> {
    Text,
    Placeholder(&'a [Placement<'a>]),
    Pixels(&'a [ResidentImage]),
}

#[derive(Clone, Copy, PartialEq)]
enum Upload {
    First,
    Bw,
    #[cfg(feature = "ssd1677-resident")]
    Gray,
}

struct BandTurn<'a, 'b, P, C> {
    call: &'a Call<'b, P, C>,
    body: Body<'a>,
    highlights: super::super::Highlights,
    dither: bool,
    mixed: bool,
    absolute: bool,
    source: Cell<MaybeUninit<DisplayPlaneSource>>,
    status: RefCell<Option<Status>>,
    fonts: RefCell<Option<crate::font_runtime::PresentationFonts>>,
    upload: Cell<Upload>,
}

#[inline(always)]
pub(super) fn render<P: physical::Physical, C: Context>(
    call: &Call<'_, P, C>,
) -> Result<bool, Refusal> {
    if !call.replay.context.text_only() {
        return render_image(call);
    }
    present(call, Body::Text)
}

pub(super) fn without_images<P: physical::Physical, C: Context>(
    call: &Call<'_, P, C>,
) -> Result<bool, Refusal> {
    let completed = present(call, Body::Text)?;
    if completed {
        history::publish(0, history::Fingerprints::Empty);
    }
    Ok(completed)
}

impl From<LoadError> for Refusal {
    fn from(error: LoadError) -> Self {
        match error {
            LoadError::Unavailable => Self::Images,
            LoadError::Allocation => Self::ImageAllocation,
        }
    }
}

#[inline(never)]
fn render_image<P: physical::Physical, C: Context>(call: &Call<'_, P, C>) -> Result<bool, Refusal> {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let geometry = call.frame.owner.frame.page();
    let placements = Placement::read_page(call.frame.arena, geometry.left, geometry.top)
        .map_err(Refusal::from)?;
    let load = || {
        ResidentImage::load_page(
            &placements,
            (panel_geometry.stride * panel_geometry.height) * 2,
        )
    };
    // Off-screen images still participate in stock's cold placeholder refresh.
    let initial =
        if placements.iter().any(|p| !p.on_screen) && call.replay.context.images_need_decode() {
            Err(LoadError::Unavailable)
        } else {
            load()
        };
    let images = match initial {
        Ok(images) => images,
        Err(LoadError::Allocation) => return Err(Refusal::ImageAllocation),
        Err(LoadError::Unavailable) => {
            if !call.replay.context.images_need_decode() {
                return Err(Refusal::Images);
            }
            if call.replay.context.has_images() && !geometry.placeholder_sent {
                if !present(call, Body::Placeholder(&placements))? {
                    return Ok(false);
                }
                call.replay.context.remember_transient();
                let frame = &call.frame.owner.frame;
                frame.set_page(PageGeometry {
                    placeholder_sent: true,
                    ..frame.page()
                });
                call.gray.take();
                call.frame.owner.frame.scratch.release();
            }
            Placement::decode_missing(&placements).map_err(Refusal::from)?;
            load()?
        }
    };
    let fingerprints = if images.len() > 1 {
        history::Fingerprints::collect(images.len(), |i| Ok(images[i].fingerprint()))?
    } else {
        history::Fingerprints::Empty
    };
    let completed = present(call, Body::Pixels(&images))?;
    if completed {
        history::publish(xp_core::crc32(call.frame.arena), fingerprints);
    }
    Ok(completed)
}

#[inline(never)]
fn present<P: physical::Physical, C: Context>(
    call: &Call<'_, P, C>,
    body: Body<'_>,
) -> Result<bool, Refusal> {
    // Read the title while the ordinary lookup still has the full footer and raster budget.
    let mut sample = call
        .replay
        .context
        .freeze_status()
        .ok_or(Refusal::StatusPaint)?;
    let highlights = if matches!(body, Body::Placeholder(_)) {
        Default::default()
    } else {
        call.replay
            .context
            .freeze_highlights()
            .ok_or(Refusal::PlanAllocation)?
    };
    let turn = unsafe {
        crate::app::stable_owner::allocate(|out: *mut BandTurn<'_, '_, P, C>| {
            out.write(BandTurn {
                call,
                body,
                absolute: render::absolute_image_planes(
                    call,
                    matches!(body, Body::Pixels(_)) && call.replay.context.has_images(),
                ),
                highlights,
                mixed: !matches!(body, Body::Text) && call.replay.context.elements() > 1,
                dither: matches!(body, Body::Pixels(_)) && !call.replay.context.has_images(),
                source: Cell::new(MaybeUninit::uninit()),
                status: RefCell::new(None),
                fonts: RefCell::new(None),
                upload: Cell::new(Upload::First),
            });
        })
    }
    .ok_or(if matches!(body, Body::Text) {
        Refusal::PlanAllocation
    } else {
        Refusal::ImageAllocation
    })?;
    if let Err(reason) = turn.prepare(&mut sample) {
        call.gray.take();
        call.frame.owner.frame.scratch.release();
        return Err(reason);
    }
    let peer = call.replay.context.painted_peer(&sample);
    drop(sample);
    if matches!(body, Body::Placeholder(_)) {
        turn.execute(Command::Display(xp_ui::scene::Refresh::Fast));
    } else {
        render::render_resident(&*turn, call.frame.owner.frame.page().inverted);
    }
    let completed = call.replay.physical.source(ptr::null_mut());
    if completed {
        history::publish_peer(peer);
    }
    Ok(completed)
}

#[cold]
pub(in crate::app::epub) fn source_lost() -> ! {
    #[cfg(crust_shipping)]
    unsafe {
        extern "C" {
            fn freeink_x3_abandon_band();
        }
        freeink_x3_abandon_band();
    }
    panic!("resident font presentation invalidated");
}

unsafe extern "C" fn paint<P: physical::Physical, C: Context>(
    ctx: *mut c_void,
    scratch: *mut u8,
    y: u16,
    rows: u16,
) -> u32 {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let turn = &*ctx.cast::<BandTurn<'_, '_, P, C>>();
    let count = usize::from(rows);
    #[cfg(feature = "ssd1677-resident")]
    if turn.upload.get() == Upload::Gray {
        let p = turn.call.replay.physical;
        let mut begin = physical::Op::new(physical::Kind::StripBegin);
        begin.y = y;
        begin.rows = rows;
        begin.buffer = scratch;
        p.operation(&begin);
        scratch.write_bytes(0, count * panel_geometry.stride);
        if !turn.paint_body(false) {
            source_lost();
        }
        p.operation(&physical::Op::new(physical::Kind::StripEnd));
        return 0;
    }
    if turn.upload.replace(Upload::Bw) != Upload::First && !turn.raster(scratch, y, rows, true) {
        source_lost();
    }
    if turn.call.frame.owner.frame.page().inverted {
        for byte in slice::from_raw_parts_mut(scratch, count * panel_geometry.stride) {
            *byte = !*byte;
        }
    }
    0
}

unsafe extern "C" fn paint_plane<P: physical::Physical, C: Context>(
    ctx: *mut c_void,
    dest: *mut u8,
    y: u16,
    rows: u16,
    plane: u8,
) -> u32 {
    let turn = &*ctx.cast::<BandTurn<'_, '_, P, C>>();
    turn.upload.set(Upload::Bw);
    let Some(mut target) = gray::snapshot() else {
        return 1;
    };
    let absolute = plane != 0 && turn.absolute;
    let g = &mut target.glyphs;
    g.buffer = dest;
    g.origin_y = i32::from(y);
    g.rows = i32::from(rows);
    g.buffer_len = (g.rows * g.stride) as u32;
    g.strip = 1;
    g.plane = plane;
    g.absolute = u8::from(absolute);
    let count = g.buffer_len as usize;
    dest.write_bytes(if plane == 0 || absolute { 255 } else { 0 }, count);
    if plane == 0 {
        turn.highlights.paint(g);
    }
    let ok = turn.paint_into(
        &target,
        plane != 0 && !absolute && !turn.call.replay.context.text_aa(),
    );
    let strip = slice::from_raw_parts_mut(dest, count);
    if plane == 0 || absolute {
        turn.status
            .borrow()
            .as_ref()
            .unwrap()
            .overlay(strip, y.into(), rows.into());
    }
    if plane == 0 && turn.call.frame.owner.frame.page().inverted {
        for byte in strip {
            *byte = !*byte;
        }
    }
    u32::from(!ok)
}

impl<P: physical::Physical, C: Context> BandTurn<'_, '_, P, C> {
    #[inline(never)]
    fn prepare(&self, sample: &mut C::BandStatus) -> Result<(), Refusal> {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let call = self.call;
        if !call.frame.allocate(
            call.resources,
            PlaneBuffer::Scratch,
            panel_geometry.stride * ROWS,
        ) {
            return Err(Refusal::Scratch);
        }
        let scratch = call.frame.buffer(PlaneBuffer::Scratch);
        Status::prepare_target(self).ok_or(Refusal::StatusTarget)?;
        let context = call.replay.context;
        let stamp = {
            let mut status = self.status.borrow_mut();
            let target = &mut status.as_mut().unwrap().target;
            if !context.prepare_status(sample, target) {
                return Err(Refusal::StatusPaint);
            }
            unsafe {
                (*(*target.fonts).registry.generation).load(core::sync::atomic::Ordering::Acquire)
            }
        };
        let font_identity = context.font_identity().ok_or(Refusal::Generation)?;
        self.attach(scratch, stamp)?;
        context.sample(sample);
        let mut status = self.status.borrow_mut();
        let status = status.as_mut().unwrap();
        unsafe {
            status.freeze(context, sample);
            if !matches!(self.body, Body::Placeholder(_)) {
                let images = match self.body {
                    Body::Pixels(images) => Some(super::super::ImageReceipt {
                        omitted: false,
                        fingerprint: match images {
                            [only] => only.fingerprint(),
                            _ => 0,
                        },
                        dither: self.dither,
                        mixed: self.mixed,
                    }),
                    Body::Text if !context.text_only() => Some(super::super::ImageReceipt {
                        omitted: true,
                        fingerprint: 0,
                        dither: false,
                        mixed: true,
                    }),
                    _ => None,
                };
                context.remember_status(
                    sample,
                    status.orientation,
                    font_identity,
                    status.fingerprint(),
                    images,
                );
            }
            status.overlay(
                slice::from_raw_parts_mut(
                    scratch,
                    panel_geometry.first_rows() * panel_geometry.stride,
                ),
                panel_geometry.first(),
                panel_geometry.first_rows(),
            );
        }
        Ok(())
    }
    unsafe fn raster(&self, scratch: *mut u8, y: u16, rows: u16, with_status: bool) -> bool {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let p = self.call.replay.physical;
        let mode = p.query(physical::Query::Mode);
        p.operation(&physical::Op::new(physical::Kind::Mode));
        let mut begin = physical::Op::new(physical::Kind::StripBegin);
        begin.y = y;
        begin.rows = rows;
        begin.buffer = scratch;
        p.operation(&begin);
        let length = usize::from(rows) * panel_geometry.stride;
        scratch.write_bytes(255, length);
        if !self.highlights.0.is_empty() {
            if let Some(target) = gray::snapshot() {
                self.highlights.paint(&target.glyphs);
            }
        }
        let ok = self.paint_body(false);
        let band = slice::from_raw_parts_mut(scratch, length);
        let y = usize::from(y);
        let rows = usize::from(rows);
        if with_status {
            self.status
                .borrow()
                .as_ref()
                .unwrap()
                .overlay(band, y, rows);
        }
        p.operation(&physical::Op::new(physical::Kind::StripEnd));
        let mut restore = physical::Op::new(physical::Kind::Mode);
        restore.mode = mode as u8;
        p.operation(&restore);
        ok
    }
    unsafe fn paint_body(&self, images_only: bool) -> bool {
        let Some(target) = gray::snapshot() else {
            return false;
        };
        self.paint_into(&target, images_only)
    }

    unsafe fn paint_into(
        &self,
        target: &crate::page_render::direct::Target,
        images_only: bool,
    ) -> bool {
        if matches!(self.body, Body::Text) {
            return self
                .call
                .gray
                .borrow_mut()
                .as_mut()
                .is_some_and(|plan| plan.replay_to(target));
        }
        let count = match self.body {
            Body::Pixels(images) => images.len(),
            Body::Placeholder(placements) => placements.len(),
            Body::Text => unreachable!(),
        };
        let paint = |i: usize| match self.body {
            Body::Pixels(images) => images[i].paint(target, self.dither),
            Body::Placeholder(placements) => placements[i].placeholder(target),
            Body::Text => unreachable!(),
        };
        if self.mixed && !images_only {
            self.call
                .gray
                .borrow()
                .as_ref()
                .is_some_and(|plan| plan.replay_images(target, count, paint))
        } else {
            for i in 0..count {
                paint(i);
            }
            true
        }
    }

    #[inline(never)]
    fn attach(&self, scratch: *mut u8, stamp: u32) -> Result<(), Refusal> {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let call = self.call;
        let owner =
            unsafe { call.resources.font_owner.get() }.cast::<crate::font_registry::Owner>();
        let Some(lease) = (unsafe { crate::font_runtime::FontReadLease::acquire(owner) }) else {
            return Err(Refusal::FontWriter);
        };
        if unsafe { (*(*owner).registry.generation).load(core::sync::atomic::Ordering::Acquire) }
            != stamp
        {
            return Err(Refusal::Generation);
        }
        let image_bottom = match self.body {
            Body::Pixels(images) => images.iter().map(|i| i.bottom).max().unwrap_or(0),
            Body::Placeholder(placements) => {
                placements.iter().map(|i| i.y + i.height).max().unwrap_or(0)
            }
            Body::Text => 0,
        };
        let bottom = if self.mixed || matches!(self.body, Body::Text) {
            call.prepare_gray(true, self.mixed)?;
            image_bottom.max(
                call.gray
                    .borrow()
                    .as_ref()
                    .ok_or(Refusal::UnsupportedPlan)?
                    .body_bottom(),
            )
        } else {
            image_bottom
        };
        if bottom.max(self.highlights.bottom()) > call.frame.owner.frame.page().status_top {
            let mut status = self.status.borrow_mut();
            let status = status.as_mut().unwrap();
            let (_, stride, first, end) = status.region();
            status.black = Some(
                Allocation::allocate(
                    call.resources,
                    abi::MEMORY_DEFAULT,
                    (stride * (end - first)).max(1),
                )
                .ok_or(Refusal::StatusTarget)?,
            );
        }
        // Keep the first pixel band ready before any command can reach the panel.
        if !unsafe {
            self.raster(
                scratch,
                panel_geometry.first() as u16,
                panel_geometry.first_rows() as u16,
                false,
            )
        } {
            return Err(Refusal::FirstBand);
        }
        self.source.set(MaybeUninit::new(DisplayPlaneSource {
            source: DisplaySource {
                struct_size: core::mem::size_of::<DisplayPlaneSource>() as u32,
                ctx: ptr::from_ref(self).cast_mut().cast(),
                scratch,
                capacity: (panel_geometry.stride * ROWS) as u32,
                rows: ROWS as u16,
                width: panel_geometry.width as u16,
                paint: Some(paint::<P, C>),
            },
            paint_plane: Some(paint_plane::<P, C>),
        }));
        if !call.replay.physical.source(self.source.as_ptr().cast()) {
            return Err(Refusal::Install);
        }
        let pin = lease.into_presentation();
        let valid = if !self.mixed && !matches!(self.body, Body::Text) {
            unsafe {
                (*(*owner).registry.generation).load(core::sync::atomic::Ordering::Acquire) == stamp
            }
        } else {
            call.gray
                .borrow()
                .as_ref()
                .is_some_and(|plan| unsafe { plan.current(owner) })
        };
        if !valid {
            call.replay.physical.source(ptr::null_mut());
            return Err(Refusal::Generation);
        }
        self.fonts.replace(Some(pin));
        Ok(())
    }
}

impl<P: physical::Physical, C: Context> Renderer for BandTurn<'_, '_, P, C> {
    #[cfg(feature = "ssd1677-resident")]
    fn has_whole_gray_source(&self) -> bool {
        crate::app::epub::band_geometry::BandGeometry::current().width == 800
            && matches!(self.body, Body::Text)
    }

    fn query(&self, q: Query) -> u32 {
        if matches!(q, Query::ImagesNeedDecode)
            || (matches!(q, Query::HasImages) && matches!(self.body, Body::Text))
        {
            return 0;
        }
        self.call.query(q)
    }
    fn execute(&self, cmd: Command) -> u32 {
        match cmd {
            Command::StoreBw => return 1,
            Command::RestoreBw => {
                return self
                    .call
                    .replay
                    .physical
                    .operation(&physical::Op::new(physical::Kind::Cleanup))
            }
            Command::Clear(_) | Command::Page | Command::Images
                if self.call.query(Query::OverlayCaps) & 1 == 0 =>
            {
                return 0
            }
            #[cfg(feature = "ssd1677-resident")]
            Command::CopyLsb | Command::CopyMsb if self.has_whole_gray_source() => {
                self.upload.set(Upload::Gray);
                let result = self.call.execute(cmd);
                self.upload.set(Upload::Bw);
                return result;
            }
            Command::Status => return 0,
            Command::BorrowScratch => {
                return u32::from(!self.call.frame.buffer(PlaneBuffer::Scratch).is_null())
            }
            Command::GrayBase(mode) => {
                let mut op = physical::Op::new(physical::Kind::GrayBase);
                op.mode = mode as u8;
                return self.call.replay.physical.operation(&op);
            }
            Command::Page | Command::Images => {
                if !unsafe { self.paint_body(matches!(cmd, Command::Images)) } {
                    source_lost();
                }
                return 0;
            }
            _ => {}
        }
        self.call.execute(cmd)
    }
}

/// A mono sleep picture is already in panel order. No font or file survives the capture.
pub(in crate::app::epub) struct Mono([Option<Allocation>; 7]);

impl Mono {
    // Reserve before the status mask and glyph plan split the available regions.
    #[inline(never)]
    pub(in crate::app::epub) fn reserve(
        resources: &'static abi::Resources,
    ) -> Option<alloc::boxed::Box<Self>> {
        let mut bitmap = crate::css::boxed(Self([const { None }; 7]))?;
        for (i, slot) in bitmap.0.iter_mut().enumerate() {
            let count = ROWS.min(528 - i * ROWS);
            *slot = Some(Allocation::allocate(
                resources,
                abi::MEMORY_DEFAULT,
                count * 99,
            )?);
        }
        Some(bitmap)
    }

    #[inline(never)]
    pub(in crate::app::epub) fn raster(
        &mut self,
        mut paint: impl FnMut(*mut u8, u16, u16) -> bool,
    ) -> bool {
        self.0.iter_mut().enumerate().all(|(i, slot)| {
            slot.as_mut().is_some_and(|block| {
                paint(block.as_ptr(), (i * ROWS) as u16, (block.len() / 99) as u16)
            })
        })
    }

    pub(in crate::app::epub) fn band(&self, first: i32, count: i32) -> *const u8 {
        let y = first as usize;
        let offset = y % ROWS;
        let Some(Some(block)) = self.0.get(y / ROWS) else {
            return ptr::null();
        };
        if count <= 0 || count > ROWS as i32 || (offset + count as usize) * 99 > block.len() {
            return ptr::null();
        }
        block.as_ptr().wrapping_add(offset * 99)
    }
}

pub(in crate::app::epub) struct FrozenPage {
    pub(in crate::app::epub) references: core::sync::atomic::AtomicU32,
    layout: u32,
    origin: [i16; 2],
    font: i32,
    orientation: u8,
    shared_body: bool,
    pixels: FrozenBands,
}

pub(in crate::app::epub) struct FrozenBands {
    body: Option<gray::OwnedGlyphs>,
    highlights: super::super::Highlights,
    images: alloc::vec::Vec<ResidentImage>,
    dither: bool,
    status: Status,
    target: crate::page_render::direct::Target,
}

impl FrozenPage {
    pub(in crate::app::epub) fn orientation(&self) -> u8 {
        self.orientation
    }

    pub(in crate::app::epub) fn toolbar_image_state(&self) -> u32 {
        let bands = &self.pixels;
        // The page receipt already validates each healthy illustration. Record which positions painted a placeholder.
        bands
            .images
            .iter()
            .enumerate()
            .fold(0, |state, (index, image)| {
                if image.is_placeholder() {
                    (state ^ (index as u32 + 1)).wrapping_mul(16_777_619)
                } else {
                    state
                }
            })
    }

    // Loading illustrations and preparing glyphs reach storage. Each runs from a
    // small frame; the values of the other step are not on the stack with it.
    #[inline(never)]
    pub(in crate::app::epub) unsafe fn prepare(
        resources: &'static abi::Resources,
        bytes: &[u8],
        receipt: &super::super::PageReceipt,
        sample: &crate::app::epub::render::BandStatus,
        overlay: bool,
        mono: Option<&mut Mono>,
    ) -> Option<alloc::boxed::Box<Self>> {
        if !FrozenBands::drawable(receipt) {
            return None;
        }
        let mut images = alloc::vec::Vec::new();
        if !FrozenBands::load_images(bytes, receipt, overlay, &mut images) {
            return None;
        }
        Self::prepare_body(resources, bytes, receipt, sample, &mut images, mono)
    }

    #[inline(never)]
    unsafe fn prepare_body(
        resources: &'static abi::Resources,
        bytes: &[u8],
        receipt: &super::super::PageReceipt,
        sample: &crate::app::epub::render::BandStatus,
        images: &mut alloc::vec::Vec<ResidentImage>,
        mono: Option<&mut Mono>,
    ) -> Option<alloc::boxed::Box<Self>> {
        // Each result is built in its own slot. A moved copy would lie under the page scan.
        let mut status = Status::new(resources, receipt.status_top.try_into().ok()?, usize::MAX);
        let held = status.as_mut()?;
        let mut painter = None;
        if !sample.painter(&mut held.target, &mut painter) {
            return None;
        }
        let fonts = held.target.fonts;
        let lease = crate::font_runtime::FontReadLease::acquire(fonts)?;
        let recorded = receipt.images.is_none_or(|image| image.mixed);
        let mut body = if recorded {
            gray::OwnedGlyphs::prepare(
                resources,
                bytes,
                receipt.font,
                receipt.left.into(),
                receipt.top.into(),
                fonts,
                images.len(),
                mono.is_some(),
            )
        } else {
            None
        };
        if recorded && body.is_none()
            || !held.capture_page(resources, receipt, sample, &painter, images, &body)
        {
            return None;
        }
        let Some(bitmap) = mono else {
            drop(lease);
            return Self::seal(receipt, sample, &mut body, images, &mut status);
        };
        // Paint and discard the borrowed glyphs under the same lease. The
        // caller drops the remaining page resources before publishing the bitmap.
        let mut page = Self::seal(receipt, sample, &mut body, images, &mut status)?;
        if !bitmap.raster(|buffer, first, rows| page.paint(buffer, first, rows)) {
            return None;
        }
        page.pixels.body = None;
        Some(page)
    }

    #[inline(never)]
    unsafe fn seal(
        receipt: &super::super::PageReceipt,
        sample: &crate::app::epub::render::BandStatus,
        body: &mut Option<gray::OwnedGlyphs>,
        images: &mut alloc::vec::Vec<ResidentImage>,
        status: &mut Option<Status>,
    ) -> Option<alloc::boxed::Box<Self>> {
        // The render lock keeps the panel geometry of the first check.
        let mut target = gray::snapshot()?;
        target.fonts = ptr::null();
        target.native = ptr::null_mut();
        target.glyphs.buffer = ptr::null_mut();
        target.glyphs.strip = 1;
        let highlights = sample.highlights.copy()?;
        let status = status.take()?;
        crate::app::stable_owner::allocate(|out: *mut Self| {
            out.write(Self {
                references: 1.into(),
                layout: receipt.source_crc,
                origin: [receipt.left, receipt.top],
                font: receipt.font,
                orientation: receipt.display.orientation(),
                shared_body: !receipt.images.is_some_and(|image| image.dither),
                pixels: FrozenBands {
                    highlights,
                    body: body.take(),
                    images: core::mem::take(images),
                    dither: receipt.images.is_some_and(|image| image.dither),
                    status,
                    target,
                },
            });
        })
    }

    pub(in crate::app::epub) unsafe fn paint(
        &self,
        buffer: *mut u8,
        first: u16,
        rows: u16,
    ) -> bool {
        self.pixels.paint(buffer, first, rows)
    }
}
impl FrozenBands {
    #[inline(never)]
    unsafe fn drawable(receipt: &super::super::PageReceipt) -> bool {
        gray::snapshot().is_some_and(|target| {
            target.glyphs.orientation == receipt.display.orientation()
                && target.glyphs.plane == 0
                && target.glyphs.strip == 0
        })
    }

    #[inline(never)]
    unsafe fn load_images(
        bytes: &[u8],
        receipt: &super::super::PageReceipt,
        overlay: bool,
        out: &mut alloc::vec::Vec<ResidentImage>,
    ) -> bool {
        let Some(saved) = receipt.images.filter(|i| !i.omitted) else {
            return true;
        };
        let Ok(places) = Placement::read_page(bytes, receipt.left.into(), receipt.top.into())
        else {
            return false;
        };
        let Ok(images) = ResidentImage::load_for_page(
            &places,
            receipt.source_crc,
            saved.dither,
            overlay,
            Some(saved.fingerprint),
        ) else {
            return false;
        };
        *out = images;
        true
    }

    unsafe fn paint(&self, buffer: *mut u8, first: u16, rows: u16) -> bool {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        let target = crate::page_render::direct::Target {
            glyphs: xp_core::glyph::GlyphTarget {
                buffer,
                buffer_len: u32::from(rows) * panel_geometry.stride as u32,
                origin_y: first.into(),
                rows: rows.into(),
                ..self.target.glyphs
            },
            ..self.target
        };
        let t = &target.glyphs;
        if buffer.is_null() || !t.valid() {
            return false;
        }
        buffer.write_bytes(255, t.buffer_len as usize);
        self.highlights.paint(t);
        if !self.paint_body(&target) {
            return false;
        }
        self.status.overlay(
            slice::from_raw_parts_mut(buffer, usize::from(rows) * panel_geometry.stride),
            first.into(),
            rows.into(),
        );
        true
    }

    unsafe fn paint_body(&self, target: &crate::page_render::direct::Target) -> bool {
        let t = &target.glyphs;
        match &self.body {
            Some(body) if self.images.is_empty() => body.paint(t),
            Some(body) => {
                if !body.paint_images(target, self.images.len(), |i| {
                    self.images[i].paint(target, self.dither)
                }) {
                    return false;
                }
            }
            None => {
                for image in &self.images {
                    image.paint(target, self.dither);
                }
            }
        }
        true
    }
}

pub(in crate::app::epub) struct SharedBody(core::ptr::NonNull<FrozenPage>);

impl SharedBody {
    pub(in crate::app::epub) unsafe fn borrow(
        bytes: &[u8],
        font: i32,
        x: i32,
        y: i32,
        orientation: u8,
    ) -> Option<Self> {
        #[cfg(any(not(crust_shipping), feature = "app-test"))]
        {
            let _ = (bytes, font, x, y, orientation);
            None
        }
        #[cfg(all(crust_shipping, not(feature = "app-test")))]
        {
            let owned = Self(crate::app::epub::render::pages::borrow(None)?);
            let page = owned.0.as_ref();
            (page.layout == xp_core::crc32(bytes)
                && page.font == font
                && page.shared_body
                && page.orientation == orientation
                && page.origin.map(i32::from) == [x, y])
            .then_some(owned)
        }
    }

    pub(in crate::app::epub) unsafe fn paint(
        &self,
        target: &crate::page_render::direct::Target,
    ) -> bool {
        self.0.as_ref().pixels.paint_body(target)
    }
}

impl Drop for SharedBody {
    fn drop(&mut self) {
        #[cfg(all(crust_shipping, not(feature = "app-test")))]
        unsafe {
            crate::app::epub::render::xp_epub_release_page(self.0.as_ptr())
        };
    }
}

#[cfg(not(feature = "app-test"))]
#[path = "xtc_status.rs"]
pub(in crate::app::epub) mod xtc_status;
