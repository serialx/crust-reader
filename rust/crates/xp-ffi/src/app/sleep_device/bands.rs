//! The HAL borrows the installed source until the synchronous transfer ends.
//! No storage, decoding or allocation is allowed in a panel callback.
use super::super::alloc::boxed::Box;
use super::*;
use crate::{
    display_source::{DisplayPlaneSource, DisplaySource},
    font_runtime::screen::*,
    page_render::direct::{xp_native_render_target, Target},
    ui_plan::{self as plan, Plan},
};
use app::{
    abi,
    resources::Buffer,
    stable_owner::{allocate, StableOwner},
};
use art::{Base, Paint, Plane, Refused};
use core::{
    mem::{size_of, MaybeUninit},
    ptr, slice,
};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    model::Metrics,
    scene::{Arena, Kind as Cmd},
};

extern "C" {
    fn xp_native_sleep_logo() -> *const u8;
    fn xp_native_sleep_moon() -> *const u8;
    fn xp_native_sleep_swap(parked: Raw) -> Raw;
    fn xp_native_sleep_abandon();
}

mod overlay;
pub(super) struct Parked(Raw);
impl Drop for Parked {
    fn drop(&mut self) {
        unsafe {
            xp_native_sleep_swap(self.0);
        }
    }
}

fn target() -> Option<(Target, bool)> {
    let g = geometry();
    let mut page = MaybeUninit::uninit();
    let cache = unsafe { xp_native_render_target(page.as_mut_ptr()) != 0 };
    let page = unsafe { page.assume_init() };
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
    Some((page, cache))
}

// SDK bitmaps are already in physical row order. Only the origin rotates.
fn position(c: &Command, t: &GlyphTarget) -> xp_ui::scene::Rect {
    let mut r = c.rect;
    let w = t.width as i16;
    let h = t.height as i16;
    (r.x, r.y) = match t.orientation {
        0 => (r.y, h - r.x - r.h),
        1 => (w - r.x - r.w, h - r.y - r.h),
        2 => (w - r.y - r.w, r.x),
        _ => (r.x, r.y),
    };
    r
}

pub(super) struct Scene {
    plan: Box<Plan>,
    previous: *mut Previous,
    invert: bool,
    generation: u32,
}
pub(super) struct Moon {
    previous: *mut Previous,
    x: i32,
    y: i32,
}
enum Picture {
    Packed(*const art::Frame),
    Cached(Option<xp_core::image::overlay::Ready>),
}
struct Image {
    picture: Picture,
    previous: *mut Previous,
    absolute: bool,
    invert: bool,
    pass: u8,
}

struct Frame<T> {
    content: T,
    _strip: Option<Buffer>,
    target: GlyphTarget,
    first: bool,
    wire: bool,
    source: DisplayPlaneSource,
}
pub(super) struct Installed<T>(Option<StableOwner<Frame<T>>>);
impl<T> Installed<T> {
    // Only called outside synchronous transfers with exclusive access
    // to the installed handle or the parked fallback.
    fn idle(&mut self) -> Option<&mut Frame<T>> {
        let owner = self.0.as_ref()?;
        Some(unsafe { owner.pointer().as_mut() })
    }

    pub(super) fn buffered() -> Self {
        Self(None)
    }
}
impl<T> Drop for Installed<T> {
    fn drop(&mut self) {
        if self.0.is_some() {
            unsafe {
                (app::app().unwrap().epub.display_source)(ptr::null_mut());
            }
        }
    }
}
impl<T> Frame<T> {
    fn new(
        app: &App,
        target: GlyphTarget,
        content: T,
        shared: *mut u8,
        wire: bool,
        feed: unsafe extern "C" fn(Raw, *mut u8, u16, u16) -> u32,
        plane: Option<crate::display_source::PaintPlane>,
    ) -> Option<Box<Self>> {
        let g = geometry();
        let capacity = g.stride * 80;
        let strip = if shared.is_null() {
            Some(Buffer::allocate(
                app.resources,
                abi::MEMORY_DEFAULT,
                capacity,
            )?)
        } else {
            None
        };
        let scratch = strip.as_ref().map_or(shared, Buffer::as_ptr);
        let source = DisplayPlaneSource {
            source: DisplaySource {
                struct_size: if plane.is_some() {
                    size_of::<DisplayPlaneSource>()
                } else {
                    size_of::<DisplaySource>()
                } as u32,
                ctx: ptr::null_mut(),
                scratch,
                capacity: capacity as u32,
                rows: 80,
                width: g.width as u16,
                paint: Some(feed),
            },
            paint_plane: plane,
        };
        unsafe {
            allocate::<Self>(|p| {
                p.write(Self {
                    content,
                    _strip: strip,
                    target,
                    first: true,
                    wire,
                    source,
                })
            })
        }
    }
    fn install(self: Box<Self>, app: &App) -> Option<Installed<T>> {
        // The HAL keeps both the descriptor and its context through the
        // last transfer. Move only the stable handle after publishing them.
        let owner = StableOwner::from(self);
        let frame = owner.pointer().as_ptr();
        unsafe {
            (*frame).source.source.ctx = frame.cast();
            if (app.epub.display_source)(ptr::addr_of_mut!((*frame).source.source)) == 0 {
                return None;
            }
        }
        Some(Installed(Some(owner)))
    }
    fn ready(&mut self, dest: *mut u8, y: u16, n: u16) -> bool {
        let g = geometry();
        dest == self.source.source.scratch
            && n > 0
            && n <= 80
            && usize::from(y) + usize::from(n) <= g.height
            && (!self.first || (usize::from(y) == g.first() && usize::from(n) == g.first_rows()))
    }
    unsafe fn complete(&mut self, dest: *mut u8, n: u16) -> u32 {
        self.first = false;
        if self.wire {
            for b in slice::from_raw_parts_mut(dest, n as usize * self.target.stride as usize) {
                *b = !*b
            }
        }
        0
    }
}

// A message may borrow the underlay's own strip. Finish the read before
// mutating those bytes when the two addresses coincide.
unsafe fn underlay(rows: *mut Previous, dest: *mut u8, y: i32, n: i32, invert: bool) -> bool {
    let len = n as usize * geometry().stride;
    if rows.is_null() || matches!(*rows, Rows::Empty) {
        ptr::write_bytes(dest, 255, len);
        return true;
    }
    let Some(data) = (*rows).band(y, n) else {
        return false;
    };
    if data.as_ptr() != dest.cast_const() {
        ptr::copy_nonoverlapping(data.as_ptr(), dest, len)
    }
    if invert {
        for b in slice::from_raw_parts_mut(dest, len) {
            *b = !*b
        }
    }
    true
}
impl Frame<Scene> {
    unsafe fn raster(&mut self, first: i32, count: i32) -> bool {
        let t = &mut self.target;
        t.origin_y = first;
        t.rows = count;
        t.strip = 1;
        t.buffer = self.source.source.scratch;
        t.buffer_len = (count * t.stride) as u32;
        if !self.content.previous.is_null()
            && !underlay(
                self.content.previous,
                t.buffer,
                first,
                count,
                self.content.invert,
            )
        {
            return false;
        }
        if !plan::xp_ui_plan_replay(&self.content.plan, t) {
            return false;
        }
        if self.content.previous.is_null() && self.content.invert {
            for b in slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize) {
                *b = !*b
            }
        }
        true
    }
}
#[export_name = "xp_sleep_scene_feed"]
unsafe extern "C" fn scene_feed(raw: Raw, dest: *mut u8, y: u16, n: u16) -> u32 {
    let frame = &mut *raw.cast::<Frame<Scene>>();
    if !frame.ready(dest, y, n) || (!frame.first && !frame.raster(y.into(), n.into())) {
        if frame.target.width != 800 || app::app().unwrap().epub.query(Query::IsUc8279) == 0 {
            xp_native_sleep_abandon()
        }
        return 1;
    }
    frame.complete(dest, n)
}
impl Frame<Moon> {
    unsafe fn raster(&mut self, y: i32, n: i32) -> bool {
        let dest = self.source.source.scratch;
        let m = &self.content;
        if !underlay(m.previous, dest, y, n, false) {
            return false;
        }
        if m.x < 0 || m.y < 0 {
            return true;
        }
        let stride = self.target.stride;
        let bits = xp_native_sleep_moon();
        for j in y.max(m.y)..(y + n).min(m.y + 48) {
            for i in 0..48.min(self.target.width - m.x) {
                let column = i + m.x;
                let byte = &mut *dest.add(((j - y) * stride + column / 8) as usize);
                let mask = 0x80 >> (column & 7);
                let bit = *bits.add(((j - m.y) * 6 + i / 8) as usize) & (0x80 >> (i & 7));
                *byte = (*byte & !mask) | if bit != 0 { mask } else { 0 };
            }
        }
        true
    }
}
#[export_name = "xp_sleep_moon_feed"]
unsafe extern "C" fn moon_feed(raw: Raw, dest: *mut u8, y: u16, n: u16) -> u32 {
    let frame = &mut *raw.cast::<Frame<Moon>>();
    if !frame.ready(dest, y, n) || (!frame.first && !frame.raster(y.into(), n.into())) {
        xp_native_sleep_abandon();
        return 1;
    }
    frame.complete(dest, n)
}
impl sleep::Moon for Installed<Moon> {
    fn logical_band(&mut self, first: usize, count: usize) -> Option<&[u8]> {
        let f = unsafe { self.0.as_ref()?.pointer().as_mut() };
        unsafe {
            f.raster(first as i32, count as i32)
                .then(|| slice::from_raw_parts(f.source.source.scratch, count * geometry().stride))
        }
    }
}
pub(super) fn moon(d: &Device, previous: &mut Previous) -> Option<Installed<Moon>> {
    let command = d.moon_command()?;
    let (page, _) = target()?;
    let r = position(&command, &page.glyphs);
    let content = Moon {
        previous,
        x: r.x.into(),
        y: r.y.into(),
    };
    let g = geometry();
    let mut f = Frame::new(
        d.app,
        page.glyphs,
        content,
        ptr::null_mut(),
        d.app.epub.query(Query::Inverted) != 0,
        moon_feed,
        None,
    )?;
    if !unsafe { f.raster(g.first() as i32, g.first_rows() as i32) } {
        return None;
    }
    f.install(d.app)
}
struct Fonts<'a>(&'a app::abi::Resources);
impl Metrics for Fonts<'_> {
    fn width(&mut self, font: i32, bytes: &[u8], style: u8) -> i32 {
        unsafe { self.0.text_width(abi::Text::from_bytes(bytes), font, style) }
    }
    fn line_height(&mut self, font: i32) -> i32 {
        unsafe { self.0.line_height(font) }
    }
}
#[inline(never)]
unsafe fn record(
    d: &Device,
    page: &Target,
    cache: bool,
    commands: &[Command],
    popup: bool,
) -> Option<Box<Plan>> {
    let t = &page.glyphs;
    let fonts = page.fonts;
    let budget = 24 * 1024 - if popup { 16 } else { 0 };
    let mut plan = Box::from_raw(
        NonNull::new(plan::xp_ui_plan_create(
            t.width as u16,
            t.height as u16,
            budget,
        ))?
        .as_ptr(),
    );
    let files = (!popup
        || crate::font_sd::control(fonts)
            .face(commands.last()?.font)
            .is_some())
        && plan::files::xp_font_files_begin(fonts);
    let pin = popup && !files;
    if !(if pin {
        xp_font_screen_pin_resident(fonts)
    } else {
        xp_font_screen_scan_pixels(fonts)
    }) {
        if files {
            plan::files::xp_font_files_cancel(fonts)
        }
        return None;
    }
    for c in commands {
        if c.kind == Cmd::Clear as u8 {
            plan::xp_ui_plan_clear(&mut plan, 255)
        } else if c.kind == Cmd::Fill as u8 {
            plan::xp_ui_plan_shape(&mut plan, c, t.clip, t.orientation);
        } else if c.kind == Cmd::Bitmap as u8 {
            let image = plan::Image {
                bits: xp_native_sleep_logo(),
                rect: position(c, t),
                width: 120,
                height: 120,
                mode: 0,
                rotation: 0,
                flags: 4,
            };
            plan::xp_ui_plan_image(
                &mut plan,
                &image,
                xp_core::glyph::Clip {
                    left: 0,
                    top: 0,
                    right: t.width,
                    bottom: t.height,
                },
                3,
                true,
            );
        } else {
            let text = d.label(if popup { 0 } else { c.resource });
            app::text_paint::draw(
                c,
                text.bytes().unwrap_or_default(),
                page,
                cache,
                ptr::from_mut(&mut *plan).cast(),
            );
        }
    }
    let ok = if pin {
        xp_font_screen_end(fonts)
    } else {
        !matches!(
            xp_font_screen_load_pixels(fonts, 1, ptr::from_mut(&mut *plan).cast()),
            ScreenPixels::Failed | ScreenPixels::Reloaded
        )
    };
    if files {
        plan::files::xp_font_files_cancel(fonts)
    }
    (ok && plan::xp_ui_plan_ready(&plan)).then_some(plan)
}
#[inline(never)]
fn scene(
    d: &Device,
    commands: &[Command],
    previous: *mut Previous,
    invert: bool,
    shared: *mut u8,
) -> Option<Installed<Scene>> {
    use core::sync::atomic::Ordering;
    let popup = !previous.is_null();
    let wire = d.app.epub.query(Query::Inverted) != 0;
    if !popup && wire {
        return None;
    }
    let (page, cache) = target()?;
    let g = geometry();
    unsafe {
        let generation = &*(*page.fonts).registry.generation;
        let plan = record(d, &page, cache, commands, popup)?;
        let content = Scene {
            plan,
            previous,
            invert,
            generation: generation.load(Ordering::Acquire),
        };
        let mut f = Frame::new(d.app, page.glyphs, content, shared, wire, scene_feed, None)?;
        if !f.raster(g.first() as i32, g.first_rows() as i32)
            || generation.load(Ordering::Acquire) != f.content.generation
            || (d.app.epub.query(Query::Inverted) != 0) != wire
        {
            return None;
        }
        let expected = f.content.generation;
        let frame = f.install(d.app)?;
        (generation.load(Ordering::Acquire) == expected).then_some(frame)
    }
}
pub(super) fn reserve(d: &Device, c: &[Command], dark: bool) -> Option<(Installed<Scene>, Parked)> {
    let frame = scene(d, c, ptr::null_mut(), dark, ptr::null_mut())?;
    let parked = unsafe { xp_native_sleep_swap(ptr::null_mut()) };
    (!parked.is_null()).then(|| (frame, Parked(parked)))
}
pub(super) fn blank(d: &Device, c: &[Command]) -> Option<Installed<Scene>> {
    scene(d, c, ptr::null_mut(), false, ptr::null_mut())
}
pub(super) fn message(d: &Device, rows: &mut Previous, invert: bool) -> Option<Installed<Scene>> {
    let mut facts = app::popup::Facts::default();
    let mut commands = [Command::default(); 3];
    let mut arena = Arena::new(&mut commands, &mut [], &mut []).ok()?;
    unsafe {
        (d.app.resources.popup_facts)(&mut facts);
        xp_ui::dictionary::popup::view(
            &facts.layout,
            d.label(0).bytes()?,
            &mut Fonts(d.app.resources),
            &mut arena,
        )
        .ok()?;
    }
    let commands = arena.finish(Refresh::None, 1).ok()?.commands;
    scene(d, commands, rows, invert, rows::scratch(rows))
}
impl Frame<Image> {
    unsafe fn raster(&mut self, dest: *mut u8, y: u16, n: u16, plane: u8) -> bool {
        let c = &mut self.content;
        let t = &self.target;
        let image = xp_core::image::frame::Target {
            data: dest,
            len: n as usize * t.stride as usize,
            stride: t.stride,
            origin: y.into(),
            rows: n.into(),
            width: t.width,
            height: t.height,
            mode: plane,
            orientation: t.orientation,
            absolute: 0,
        };
        let background = if !c.previous.is_null()
            && (plane == 0 || c.absolute)
            && !matches!(*c.previous, Rows::Empty)
        {
            let Some(src) = (*c.previous).band(y.into(), n.into()) else {
                return false;
            };
            Some(src)
        } else {
            None
        };
        match &c.picture {
            Picture::Packed(frame) => (**frame)
                .paint(image, background, c.invert, c.absolute)
                .is_ok(),
            Picture::Cached(Some(ready)) => {
                let Ok(bytes) = ready.band(y.into(), n.into()) else {
                    return false;
                };
                // The prepared X4 feed owns the entire 80-row strip. Only
                // 40 rows go to the wire. Report coverage once per plane.
                let count = !c.absolute && n == 40 && y == 0;
                let len = bytes.len() + if count { 4 } else { 0 };
                if dest != self.source.source.scratch || len > self.source.source.capacity as usize
                {
                    return false;
                }
                let (strip, tail) = slice::from_raw_parts_mut(dest, len).split_at_mut(bytes.len());
                strip.copy_from_slice(bytes);
                if count {
                    tail.copy_from_slice(&ready.relative_ones().to_ne_bytes());
                }
                true
            }
            Picture::Cached(None) => false,
        }
    }
}
#[export_name = "xp_sleep_image_feed"]
unsafe extern "C" fn image_feed(raw: Raw, dest: *mut u8, y: u16, n: u16) -> u32 {
    let f = &mut *raw.cast::<Frame<Image>>();
    if !f.ready(dest, y, n) || (!f.first && !f.raster(dest, y, n, f.content.pass)) {
        xp_native_sleep_abandon();
        return 1;
    }
    f.complete(dest, n)
}
#[export_name = "xp_sleep_image_plane"]
unsafe extern "C" fn image_plane(raw: Raw, dest: *mut u8, y: u16, n: u16, plane: u8) -> u32 {
    let f = &mut *raw.cast::<Frame<Image>>();
    f.first = false;
    if f.raster(dest, y, n, plane) {
        0
    } else {
        1
    }
}
pub(super) struct Output<'a, 'b> {
    device: &'a Device<'b>,
    previous: Option<&'a mut Previous>,
    installed: Installed<Image>,
    pass: u8,
}
impl art::Transfer for Output<'_, '_> {
    fn half(&mut self) {
        self.device.transfer(sleep::Transfer::Half)
    }
    fn base(&mut self, mode: Base) -> bool {
        self.device.base(mode)
    }
    fn copy(&mut self, plane: Plane) {
        self.device.copy(plane)
    }
    fn display_gray(&mut self) {
        self.device.physical(Kind::GrayDisplay, 0, 0);
    }
}
impl art::Bands for Output<'_, '_> {
    fn blank(&mut self) {
        sleep::blank(self.device);
    }
    fn has_background(&self) -> bool {
        self.previous
            .as_deref()
            .is_some_and(|rows| !matches!(rows, Rows::Empty))
    }
    fn prepare_background(&mut self) -> Paint {
        self.previous
            .as_deref_mut()
            .is_some_and(Rows::prepare)
            .then_some(())
            .ok_or(Refused)
    }
    fn reset_background(&mut self) {
        if let Some(p) = self.previous.take() {
            p.reset()
        }
    }
    #[inline(never)]
    fn copy_background(&mut self, frame: &mut art::Frame, invert: bool) -> Paint {
        let rows = self.previous.as_deref_mut().ok_or(Refused)?;
        let (page, _) = target().ok_or(Refused)?;
        if !rows.prepare() {
            return Err(Refused);
        }
        let g = geometry();
        loop {
            for first in (0..g.height).step_by(80) {
                let count = 80.min(g.height - first) as i32;
                let band = rows.band(first as i32, count).ok_or(Refused)?;
                frame.background(
                    page.glyphs.orientation,
                    first as i32,
                    g.stride,
                    band,
                    invert,
                );
            }
            if !frame.page_again() {
                break;
            }
        }
        // The decoder needs this memory in one piece, also what the glyphs of the
        // status bar hold. Another picture can ask for the page again.
        rows.park();
        sleep::Host::release_fonts(self.device);
        Ok(())
    }
    fn pass(&mut self, plane: Plane) {
        self.pass = plane as u8;
        if let Some(f) = self.installed.idle() {
            if f.target.width == 800 && f.content.pass != self.pass {
                f.first = false
            }
            f.content.pass = self.pass;
        }
    }
    fn install(&mut self, frame: &art::Frame, absolute: bool, invert: bool) -> Paint {
        let (page, _) = target().ok_or(Refused)?;
        let previous = self
            .previous
            .as_deref_mut()
            .filter(|_| frame.sparse())
            .map_or(ptr::null_mut(), ptr::from_mut);
        let content = Image {
            picture: Picture::Packed(frame),
            previous,
            absolute,
            invert,
            pass: self.pass,
        };
        let mut f = Frame::new(
            self.device.app,
            page.glyphs,
            content,
            ptr::null_mut(),
            false,
            image_feed,
            Some(image_plane),
        )
        .ok_or(Refused)?;
        let g = geometry();
        if !unsafe {
            f.raster(
                f.source.source.scratch,
                g.first() as u16,
                g.first_rows() as u16,
                self.pass,
            )
        } {
            return Err(Refused);
        }
        self.installed = f.install(self.device.app).ok_or(Refused)?;
        Ok(())
    }
    fn uninstall(&mut self) {
        self.installed = Installed(None);
        self.pass = 0;
    }
}
pub(super) struct Artwork<'a, 'b> {
    card: card::Card<'a>,
    out: Output<'a, 'b>,
    scratch: Scratch,
}

pub(super) fn artwork<'a, 'b>(
    device: &'a Device<'b>,
    previous: Option<&'a mut Previous>,
) -> Artwork<'a, 'b> {
    Artwork {
        scratch: Scratch::default(),
        card: card::Card(device.app),
        out: Output {
            device,
            previous,
            installed: Installed(None),
            pass: 0,
        },
    }
}
impl<'a, 'b> Artwork<'a, 'b> {
    pub(super) fn draw<'s>(
        &'s mut self,
        screen: art::Screen,
        panel: &'s art::Panel,
    ) -> art::Artwork<'s, card::Card<'a>, Scratch, Output<'a, 'b>> {
        art::Artwork {
            card: &self.card,
            scratch: &mut self.scratch,
            out: &mut self.out,
            panel,
            screen,
        }
    }
}
