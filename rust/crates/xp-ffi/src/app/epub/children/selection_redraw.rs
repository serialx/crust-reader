//! Capture the displayed span and footer before the selector releases its pages.
use super::*;
use xp_core::glyph::GlyphTarget;
use xp_ui::dictionary::{
    paint,
    selection::{Layout, State, Word},
};

use super::super::selection_bands::{physical_clip, SelectionPage};

pub(in crate::app::epub::children::lookup_bands) struct Selection {
    state: State,
    layout: Layout,
    words: Vec<Word>,
}

impl Selection {
    unsafe fn capture(state: &State, layout: &Layout, words: &[Word]) -> Option<Self> {
        if layout.touch != 0 || !state.valid(words) {
            return None;
        }
        let (first, last) = state.bounds();
        let span = &words[first..=last];
        let mut records = Vec::new();
        records.try_reserve_exact(span.len()).ok()?;
        for word in span {
            records.push(Word {
                text: ptr::null(),
                ..*word
            });
        }
        let mut state = *state;
        state.selected -= first as i32;
        if state.range_start >= 0 {
            state.range_start -= first as i32;
        }
        Some(Self {
            state,
            layout: *layout,
            words: records,
        })
    }
    pub(super) unsafe fn paint_words(&self, target: &mut GlyphTarget) -> Result<(), Error> {
        let clip = self.layout.safe;
        let old = target.clip;
        target.clip = xp_core::glyph::Clip {
            left: i32::from(clip.x),
            top: i32::from(clip.y),
            right: i32::from(clip.x) + i32::from(clip.w),
            bottom: i32::from(clip.y) + i32::from(clip.h),
        };
        let result = paint::paint(&self.state, &self.words, &self.layout, target);
        target.clip = old;
        result
    }

    pub(super) unsafe fn footer(&self, resources: &abi::Resources) -> Result<(), Error> {
        crate::app::epub::children::selection_scene::footer(resources, &self.state);
        Ok(())
    }
}

unsafe fn capture(
    page: &SelectionPage,
    state: &State,
    layout: &Layout,
    words: &[Word],
    repeat: bool,
    first_page: &mut abi::Text,
) -> Option<Box<Rows>> {
    let selection = Selection::capture(state, layout, words)?;
    let clip = physical_clip(page.clip, gray::snapshot()?.glyphs.orientation)?;
    let recipe = Recipe {
        page: None,
        font: page.font,
        x: page.x,
        y: page.y,
        clip: Some(clip),
        decoration: Decoration::Words(selection),
    };
    Rows::new(
        recipe,
        Some(slice::from_raw_parts(page.bytes, page.len)),
        repeat,
        first_page,
    )
}

#[cfg(target_os = "none")]
use crate::app::epub::children::selection_render;

#[cfg(target_os = "none")]
unsafe fn page(
    frame: &selection_render::Frame,
    painted: &xp_ui::dictionary::selection::Painted,
) -> SelectionPage {
    SelectionPage {
        bytes: frame.bytes,
        len: frame.len,
        font: frame.font,
        x: frame.left + painted.offset_x,
        y: frame.top + painted.offset_y,
        clip: (*frame.layout).safe,
    }
}

#[cfg(target_os = "none")]
unsafe extern "C" fn replay<const BOOK: bool>(
    owner: *const c_void,
    _: &Sample,
    repeat: bool,
    first_page: &mut abi::Text,
) -> *mut c_void {
    let frame = if BOOK {
        (*owner.cast::<crate::app::epub::children::clip::Clip>()).loan(true)
    } else {
        selection_render::Frame::borrow(owner.cast_mut(), true)
    };
    capture(
        &page(&frame, &*frame.painted),
        &*frame.state,
        &*frame.layout,
        slice::from_raw_parts(frame.words, frame.count as usize),
        repeat,
        first_page,
    )
    .map_or(ptr::null_mut(), |rows| Box::into_raw(rows).cast())
}

struct Wire<'a> {
    rows: &'a mut Rows,
    scratch: *mut u8,
    inverted: bool,
}

unsafe extern "C" fn feed(ctx: *mut c_void, buf: *mut u8, first: u16, rows: u16) -> u32 {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let w = &mut *ctx.cast::<Wire>();
    if buf != w.scratch || xp_dictionary_rows_band(w.rows, first.into(), rows.into()) != buf {
        crate::app::epub::render_resources::renderer::source_lost()
    }
    if w.inverted {
        for b in slice::from_raw_parts_mut(buf, usize::from(rows) * panel_geometry.stride) {
            *b = !*b;
        }
    }
    0
}

#[cfg(target_os = "none")]
#[inline(never)]
pub(in crate::app::epub::children) unsafe fn present(
    owner: selection_render::Source,
    frame: &selection_render::Frame,
) -> Option<()> {
    let page = &page(frame, &*frame.next);
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let leaves = crate::app::app()?.epub;
    if leaves.query(Query::UsesBandPath) == 0
        || leaves.query(Query::IsBw) == 0
        || page.bytes.is_null()
    {
        return None;
    }
    let mut first_page = abi::Text::from_bytes(b"");
    let mut rows = capture(
        page,
        &*frame.state,
        &*frame.layout,
        slice::from_raw_parts(frame.words, frame.count as usize),
        false,
        &mut first_page,
    )?;
    rows.prepare(Some(slice::from_raw_parts(page.bytes, page.len)))?;
    let scratch = rows.pixels.as_ref()?.scratch.as_ptr();
    let last = panel_geometry.first();
    if xp_dictionary_rows_band(&mut rows, last as i32, panel_geometry.first_rows() as i32).is_null()
    {
        return refused(leaves, b"Band refusal: lookup band");
    }
    let mut wire = Wire {
        rows: &mut rows,
        scratch,
        inverted: leaves.query(Query::Inverted) != 0,
    };
    let mut source = DisplaySource {
        struct_size: core::mem::size_of::<DisplaySource>() as u32,
        ctx: ptr::from_mut(&mut wire).cast(),
        scratch,
        capacity: (panel_geometry.stride * ROWS) as u32,
        rows: ROWS as u16,
        width: panel_geometry.width as u16,
        paint: Some(feed),
    };
    if !leaves.source(&mut source) {
        return refused(leaves, b"Band refusal: source-install (words)");
    }
    selection_render::commit(owner, Refresh::Fast as u8);
    if !leaves.source(ptr::null_mut()) {
        crate::app::epub::render_resources::renderer::source_lost();
    }
    drop(rows);
    match owner {
        selection_render::Source::Book(b) => {
            xp_native_dictionary_publish(frame.storage(), b.cast(), replay::<true>, None, false)
        }
        selection_render::Source::Definition(d) => {
            xp_native_dictionary_publish(frame.storage(), d, replay::<false>, None, false)
        }
    }
    Some(())
}
