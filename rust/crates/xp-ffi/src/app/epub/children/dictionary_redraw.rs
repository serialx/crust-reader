//! A completed dictionary child lends its model only while capturing a consumer's rows.
use super::*;
use crate::app::stable_owner::allocate;
use crate::page_render::direct::Target;
use alloc::boxed::Box;
use xp_ui::{
    ffi::Paint,
    model::Metrics,
    scene::{Command, Error, Rect},
};

use super::publication;
pub(super) use super::publication::{Capture, Sample};

pub(super) struct LookupNotice {
    pub(super) layout: popup::Layout,
    pub(super) message: abi::Text,
}

impl Metrics for LookupNotice {
    fn width(&mut self, font: i32, _: &[u8], style: u8) -> i32 {
        unsafe {
            crate::app::app()
                .unwrap()
                .resources
                .text_width(self.message, font, style)
        }
    }
    fn line_height(&mut self, font: i32) -> i32 {
        unsafe { crate::app::app().unwrap().resources.line_height(font) }
    }
}

impl LookupNotice {
    pub(super) unsafe fn paint(&mut self, services: &abi::Resources) -> Result<(), Error> {
        if self.message.len == 0 {
            return Ok(());
        }
        extern "C" fn valid(_: *mut c_void, handle: u32, generation: u32) -> u8 {
            (handle == xp_ui::dictionary::view::MESSAGE && generation == 1).into()
        }
        unsafe extern "C" fn draw(
            p: *mut c_void,
            _: *const xp_core::glyph::GlyphTarget,
            cmd: *const Command,
            clip: Rect,
        ) {
            let message = (*p.cast::<LookupNotice>()).message;
            crate::app::app()
                .unwrap()
                .resources
                .draw_text(cmd, clip, message);
        }
        let mut commands = [Command::default(); 3];
        let mut arena = Arena::new(&mut commands, &mut [], &mut [])?;
        popup::view(
            &self.layout.clone(),
            self.message.bytes().ok_or(Error::Invalid)?,
            self,
            &mut arena,
        )?;
        let scene = arena.finish(Refresh::Fast, 1)?;
        super::super::selection_scene::paint(
            services,
            scene.commands,
            &Paint {
                context: ptr::from_mut(self).cast(),
                clear: None,
                text: None,
                resource_valid: Some(valid),
                resource: Some(draw),
            },
        )
    }
}

#[path = "selection_redraw.rs"]
mod selection_redraw;
#[cfg(crust_shipping)]
pub(in crate::app::epub::children) use selection_redraw::present as present_selection;

pub(super) enum Decoration {
    Result(definition_bands::ResultPage),
    Notice(LookupNotice),
    Words(selection_redraw::Selection),
    Footnote(super::super::footnote::Marker),
}
impl Decoration {
    unsafe fn paint(&mut self, resources: &abi::Resources) -> Result<(), Error> {
        match self {
            Self::Result(r) => r.paint(resources),
            Self::Notice(n) => n.paint(resources),
            Self::Words(w) => w.footer(resources),
            Self::Footnote(marker) => marker.paint(resources),
        }
    }
}

pub(super) struct Recipe {
    pub(super) page: Option<Buffer>,
    pub(super) font: i32,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) clip: Option<[usize; 4]>,
    pub(super) decoration: Decoration,
}
struct Pixels {
    header: Option<Box<definition_bands::Header>>,
    target: Target,
    glyphs: Option<gray::OwnedGlyphs>,
    shared: Option<crate::app::epub::render_resources::renderer::SharedBody>,
    images: Vec<ResidentImage>,
    overlays: Overlay,
    scratch: Buffer,
}
pub(super) struct Rows {
    recipe: Recipe,
    orientation: u8,
    reload_sd_font: bool,
    pixels: Option<Box<Pixels>>,
}

impl Rows {
    unsafe fn prepare(&mut self, bytes: Option<&[u8]>) -> Option<()> {
        let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
        if self.pixels.is_some() {
            return Some(());
        }
        let app = crate::app::app()?;
        let (resources, leaves) = (app.resources, app.epub);
        let recipe = &mut self.recipe;
        let scratch =
            Buffer::allocate(resources, abi::MEMORY_DEFAULT, panel_geometry.stride * ROWS)?;
        let bytes = bytes.or_else(|| {
            recipe
                .page
                .as_ref()
                .map(|buffer| slice::from_raw_parts(buffer.as_ptr(), buffer.len()))
        });
        let mut target = gray::snapshot()?;
        let header = match &mut recipe.decoration {
            Decoration::Result(result) => {
                Some(result.header(&target, resources, leaves, &scratch)?)
            }
            _ => None,
        };
        let mut images = Vec::new();
        let mut overlays = Default::default();
        if !matches!(&recipe.decoration, Decoration::Notice(n) if n.message.len == 0) {
            overlays = Overlay::prepare(resources, || recipe.decoration.paint(resources));
        }
        // The resident pixels can be gone when a sleep picture prepares these rows again.
        self.reload_sd_font = bytes.is_some()
            && Scan::sd_pixels(resources.font_owner.get().cast(), recipe.font) == Some(true);
        let _scan = with_band(leaves, scratch.as_ptr(), 0, ROWS, || {
            Scan::reader(
                leaves,
                resources,
                bytes.map(|bytes| (bytes, recipe.font, recipe.x, recipe.y)),
            )
        })?;
        let checked = PixelCheck::begin(resources.font_owner.get().cast())?;
        let _lease = FontReadLease::acquire(target.fonts)?;
        let shared = bytes.and_then(|arena| {
            crate::app::epub::render_resources::renderer::SharedBody::borrow(
                arena,
                recipe.font,
                recipe.x,
                recipe.y,
                target.glyphs.orientation,
            )
        });
        let glyphs = if let Some(bytes) = bytes.filter(|_| shared.is_none()) {
            if xp_core::page::Page::open(bytes)
                .ok()?
                .image_bounds()
                .ok()?
                .is_some()
            {
                let placements = Placement::read_page(bytes, recipe.x, recipe.y).ok()?;
                images =
                    ResidentImage::load_overlay(&placements, xp_core::crc32(bytes), false).ok()?;
            }
            Some(gray::OwnedGlyphs::prepare(
                resources,
                bytes,
                recipe.font,
                recipe.x,
                recipe.y,
                target.fonts,
                images.len(),
                false,
            )?)
        } else {
            None
        };
        checked.finish()?;
        target.fonts = ptr::null();
        target.native = ptr::null_mut();
        target.glyphs.buffer = ptr::null_mut();
        target.glyphs.strip = 1;
        self.pixels = Some(allocate(|out: *mut Pixels| {
            out.write(Pixels {
                target,
                header,
                glyphs,
                shared,
                images,
                overlays,
                scratch,
            })
        })?);
        Some(())
    }

    pub(super) unsafe fn new(
        mut recipe: Recipe,
        bytes: Option<&[u8]>,
        repeat: bool,
        first_page: &mut abi::Text,
    ) -> Option<Box<Self>> {
        if repeat {
            if let Some(bytes) = bytes {
                let copy = Buffer::allocate(
                    crate::app::app()?.resources,
                    abi::MEMORY_DEFAULT,
                    bytes.len(),
                )?;
                ptr::copy_nonoverlapping(bytes.as_ptr(), copy.as_ptr(), bytes.len());
                recipe.page = Some(copy);
            }
        }
        let orientation = gray::snapshot()?.glyphs.orientation;
        if let Some(bytes) = bytes {
            *first_page = abi::Text::from_bytes(bytes);
        }
        allocate(|out: *mut Self| {
            out.write(Self {
                recipe,
                orientation,
                reload_sd_font: false,
                pixels: None,
            })
        })
    }
}

pub(super) unsafe fn rows_band(owner: &mut Rows, first: i32, count: i32) -> *const u8 {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let Some(f) = &mut owner.pixels else {
        return ptr::null();
    };
    if !(0..panel_geometry.height as i32).contains(&first)
        || first % ROWS as i32 != 0
        || count != (ROWS as i32).min(panel_geometry.height as i32 - first)
    {
        return ptr::null();
    }
    let first = first as usize;
    let target = &mut f.target.glyphs;
    target.origin_y = first as i32;
    target.rows = count;
    target.buffer = f.scratch.as_ptr();
    target.buffer_len = count as u32 * panel_geometry.stride as u32;
    target.buffer.write_bytes(255, target.buffer_len as usize);
    if let Some(header) = &f.header {
        header.paint(target.buffer, first, count as usize);
    }
    if let Some(shared) = &f.shared {
        if !shared.paint(&f.target) {
            return ptr::null();
        }
    } else if let Some(glyphs) = &f.glyphs {
        if f.images.is_empty() {
            glyphs.paint(target);
        } else if !glyphs.paint_images(&f.target, f.images.len(), |i| {
            f.images[i].paint(&f.target, false)
        }) {
            return ptr::null();
        }
    }
    clip_body(
        slice::from_raw_parts_mut(f.scratch.as_ptr(), count as usize * panel_geometry.stride),
        owner.recipe.clip,
        first,
    );
    if let Decoration::Words(words) = &owner.recipe.decoration {
        if words.paint_words(&mut f.target.glyphs).is_err() {
            return ptr::null();
        }
    }
    if f.overlays.replay(&f.target.glyphs) {
        f.scratch.as_ptr()
    } else {
        ptr::null()
    }
}
pub(super) unsafe fn rows_prepare(owner: &mut Rows, first_page: Option<&abi::Text>) -> bool {
    if let Some(first) = first_page {
        let bytes = (!first.data.is_null()).then(|| slice::from_raw_parts(first.data, first.len));
        return owner.prepare(bytes).is_some();
    }
    if owner.pixels.is_some() {
        return true;
    }
    // Refill released SD glyphs before allocating the raster workspace for transparent sleep.
    if owner.reload_sd_font {
        let Some(page) = owner.recipe.page.as_ref() else {
            return false;
        };
        let bytes = slice::from_raw_parts(page.as_ptr(), page.len());
        if definition_bands::fonts::prepare(
            crate::app::app().unwrap().resources,
            bytes,
            owner.recipe.font,
        )
        .is_none()
        {
            return false;
        }
    }
    prepare_in_original_orientation(owner)
}

#[inline(never)]
unsafe fn prepare_in_original_orientation(owner: &mut Rows) -> bool {
    let Some(current) = gray::snapshot() else {
        return false;
    };
    let leaves = crate::app::app().unwrap().epub;
    (leaves.render_orientation)(owner.orientation);
    let complete = owner.prepare(None).is_some();
    (leaves.render_orientation)(current.glyphs.orientation);
    complete
}
pub(super) fn rows_release_pixels(owner: &mut Rows) {
    owner.pixels = None;
}
pub(super) unsafe fn rows_drop(owner: *mut Rows) {
    drop(Box::from_raw(owner));
}

unsafe extern "C" fn capture_lookup(
    raw: *const c_void,
    sample: &Sample,
    repeat: bool,
    first_page: &mut abi::Text,
) -> *mut c_void {
    let owner = &*raw.cast::<super::super::selection_owned::LookupData>();
    let [x, y] = owner.margins;
    let page = (&*owner.page.get()).as_ref().map(|p| p.borrow().arena());
    let notice = LookupNotice {
        layout: (*owner.frame.get()).popup,
        message: sample.message,
    };
    let recipe = Recipe {
        page: None,
        font: owner.font,
        x,
        y,
        clip: None,
        decoration: Decoration::Notice(notice),
    };
    Rows::new(recipe, page, repeat, first_page)
        .map_or(ptr::null_mut(), |rows| Box::into_raw(rows).cast())
}

pub(super) unsafe fn publish(
    storage: *mut c_void,
    owner: *const c_void,
    capture: Capture,
    sample: &Sample,
) {
    publication::publish(storage, owner, capture, Some(sample), false);
}

pub(super) unsafe fn publish_lookup(drawing: &Drawing<'_>, visible: bool) {
    let msg = if visible {
        drawing.message
    } else {
        abi::Text::from_bytes(b"")
    };
    let sample = Sample {
        message: msg,
        percent: 0,
        charging: false,
        clock: [0; 10],
    };
    let frame = drawing.owner.frame.get();
    publication::publish(
        ptr::addr_of_mut!((*frame).commands).cast(),
        ptr::from_ref(drawing.owner).cast(),
        capture_lookup,
        Some(&sample),
        true,
    );
}

use super::super::{footnote::Marker, selection_owned::Footnote};
unsafe extern "C" fn capture_footnote(
    raw: *const c_void,
    _: &Sample,
    repeat: bool,
    first_page: &mut abi::Text,
) -> *mut c_void {
    let mut capture = || {
        let owner = &*raw.cast::<Footnote>();
        let frame = &*owner.frame.get();
        let mut marker = Marker {
            layout: frame.region.shown,
            margins: owner.margins,
            link: None,
        };
        if owner.count != 0 {
            let [link_id, _] = *owner
                .links
                .get(usize::try_from(frame.rendering_selected).ok()?)?;
            let page = owner.page.view();
            let link = page.link(link_id).ok()?;
            marker.link = Some(Rect {
                x: link.x,
                y: link.y,
                w: link.width,
                h: link.height,
            });
        }
        let [x, y] = owner.margins;
        let recipe = Recipe {
            page: None,
            font: frame.region.shown.font,
            x,
            y,
            clip: None,
            decoration: Decoration::Footnote(marker),
        };
        Rows::new(
            recipe,
            Some(owner.page.borrow().arena()),
            repeat,
            first_page,
        )
    };
    capture().map_or(ptr::null_mut(), |rows| Box::into_raw(rows).cast())
}

pub(in super::super) unsafe fn publish_footnote(owner: &Footnote) {
    publication::publish(
        ptr::addr_of_mut!((*owner.frame.get()).commands).cast(),
        ptr::from_ref(owner).cast(),
        capture_footnote,
        None,
        false,
    );
}

// The publication occupies the idle commands at the aligned start of the frame.
const _: () = {
    use super::super::selection_owned::{FootnoteFrame, FOOTNOTE_COMMANDS};
    use core::mem::{align_of, offset_of, size_of};
    use publication::Publication;

    assert!(size_of::<Publication>() <= size_of::<[Command; FOOTNOTE_COMMANDS]>());
    assert!(offset_of!(FootnoteFrame, commands) == 0);
    assert!(align_of::<Publication>() <= align_of::<FootnoteFrame>());
};
