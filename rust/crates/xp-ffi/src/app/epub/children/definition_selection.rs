#![allow(unsafe_code)]
//! Plain selection reuses the wrapped lines. Only the child window gets packed pages.
extern crate alloc;
use super::{
    definition_owned::DefinitionSession,
    definition_physical::{SelectionLine, SelectionView},
};
use crate::app::{
    abi,
    epub::abi::{XpEpubHeap, XpEpubLeaves},
    stable_owner,
};
use alloc::vec::Vec;
use core::{ffi::c_void, ops::Range};
use xp_core::{
    bidi, page,
    section::{Kind, Record},
    text, utf8,
};
use xp_layout::page::builder::{self, Builder, Content, PackedLine};

const WINDOW: usize = 3;
const BYTES: usize = 191;
const WORDS: usize = (BYTES + 1) / 2;

impl SelectionLine {
    pub(super) fn span<'a>(&self, text: &'a [u8]) -> Option<&'a [u8]> {
        let bytes = text
            .get(self.start as usize..)?
            .get(..usize::from(self.len).min(BYTES))?;
        Some(&bytes[..utf8::safe_truncate(bytes)])
    }
}

fn words(bytes: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
    let separator = |c| matches!(c, b' ' | b'\t' | b'\r' | 1);
    let mut i = 0;
    core::iter::from_fn(move || {
        while i < bytes.len() && separator(bytes[i]) {
            i += 1;
        }
        let start = i;
        let mut previous = utf8::next(bytes, &mut i)?;
        while i < bytes.len() && !separator(bytes[i]) {
            let mut next = i;
            let Some(cp) = utf8::next(bytes, &mut next) else {
                break;
            };
            if !text::hangul(previous)
                && !text::hangul(cp)
                && (text::cjk(previous) || text::cjk(cp))
                && !text::combining(cp)
            {
                break;
            }
            previous = cp;
            i = next;
        }
        Some(start..i)
    })
}

struct Scratch {
    logical: [Range<usize>; WORDS],
    order: [u16; WORDS],
    positions: [i16; WORDS],
    sources: [u32; WORDS * 2],
    offsets: [u16; WORDS],
    text: [u8; BYTES + WORDS],
}

impl Scratch {
    #[inline(never)]
    fn append(
        &mut self,
        builder: &mut Builder<'_>,
        bytes: &[u8],
        start: u32,
        y: i16,
        measure: &impl Fn(Option<&[u8]>) -> i32,
    ) -> Option<()> {
        let mut count = 0;
        for range in words(bytes) {
            *self.logical.get_mut(count)? = range;
            count += 1;
        }
        let word = |i: usize| &bytes[self.logical[i].clone()];
        let rtl = bidi::detect_paragraph_level(bytes, 0, 64) == 1;
        // Release the shared workspace before advances, which may need it again.
        let mut reordered = false;
        if count > 1 {
            unsafe {
                if let Some(work) = crate::font_registry::acquire_bidi().as_mut() {
                    reordered = matches!(
                        bidi::visual_words(count, word, rtl, work, &mut self.order[..count]),
                        bidi::Status::Applied
                    );
                    crate::font_registry::xp_native_bidi_release();
                }
            }
        }
        let index = |i| {
            if reordered {
                usize::from(self.order[i])
            } else {
                i
            }
        };
        let mut used = 0;
        let mut x = 0;
        for n in 0..count {
            let i = index(n);
            if n > 0 {
                let prev = index(n - 1);
                let left = i.min(prev);
                let right = i.max(prev);
                // Adjacent words retain the exact separator span, even in reversed order.
                let gap = (right == left + 1)
                    .then(|| &bytes[self.logical[left].end..self.logical[right].start]);
                x += measure(gap);
            }
            let token = word(i);
            self.positions[n] = x as i16;
            x += measure(Some(token));
            self.sources[2 * n] = start + self.logical[i].start as u32;
            self.sources[2 * n + 1] = start + self.logical[i].end as u32;
            self.offsets[n] = used as u16;
            self.text[used..used + token.len()].copy_from_slice(token);
            used += token.len();
            self.text[used] = 0;
            used += 1;
        }
        let mut block = Record {
            kind: Kind::BlockStyle as u32,
            ..Record::default()
        };
        block.values[12] = rtl.into();
        let line = PackedLine {
            text: &self.text[..used],
            offsets: &self.offsets[..count],
            positions: &self.positions[..count],
            sources: &self.sources[..count * 2],
            styles: &[0; WORDS][..count],
            paragraph_start: u16::MAX,
            block,
            boundaries: &[],
            suffixes: &[],
            ruby: &&[][..],
            display: None,
            fonts: None,
        };
        builder.append(0, y, Content::Line(&line)).ok()
    }
}

// Keep the native admission budgets even with smaller scratch and on-demand element views.
fn admit(heap: unsafe extern "C" fn(*mut XpEpubHeap), bytes: usize) -> Option<()> {
    let mut out = XpEpubHeap {
        free_bytes: 0,
        largest_block: 0,
    };
    unsafe { heap(&mut out) };
    ((out.free_bytes as usize) >= bytes.checked_add(8192)? && (out.largest_block as usize) >= bytes)
        .then_some(())
}

// The current slot lends its text and lines until return, disjoint from the output pages.
// The caller clears all temporary pages on any failure.
#[inline(never)]
unsafe fn build(
    view: SelectionView,
    page: i32,
    height: i32,
    heap: unsafe extern "C" fn(*mut XpEpubHeap),
    measure: impl Fn(Option<&[u8]>) -> i32,
    reserve: impl FnOnce(*mut c_void, usize) -> bool,
    append: impl Fn(*mut c_void, &[u8]) -> Option<()>,
) -> Option<()> {
    let per_page = usize::try_from(view.per_page).ok()?.max(1);
    let first = usize::try_from(page).ok()?.checked_mul(per_page)?;
    let lines = if view.count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(view.lines, view.count)
    };
    let lines = lines.get(first..)?;
    let text = if view.text.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(view.text.data, view.text.len)
    };
    // Even an empty definition has one page. A trailing partial page uses only its own rows.
    let page_count = lines.len().div_ceil(per_page).clamp(1, WINDOW);
    let pages = || {
        (0..page_count).map(|p| {
            let start = p * per_page;
            &lines[start..(start + per_page).min(lines.len())]
        })
    };
    // Former line owner, terminated text and both logical and visual vectors on 32-bit targets.
    const SCRATCH_BUDGET: usize = 136 + BYTES + WORDS + 1 + WORDS * (2 * 24 + 2 + 2 * 8 + 2 + 4);
    admit(heap, SCRATCH_BUDGET)?;
    let mut scratch = stable_owner::allocate::<Scratch>(|p| p.write_bytes(0, 1))?;
    if !reserve(view.pages, WINDOW) {
        return None;
    }
    let mut capacity = builder::line_capacity(0, 0, 0, false, false, 0);
    for rows in pages() {
        let (mut count, mut tokens, mut size) = (0, 0, 0);
        for row in rows {
            let bytes = row.span(text)?;
            if !bytes.is_empty() {
                count += 1;
                for range in words(bytes) {
                    tokens += 1;
                    size += range.len() + 1;
                }
            }
        }
        capacity = capacity.max(builder::line_capacity(count, tokens, size, false, false, 0));
    }
    admit(heap, capacity)?;
    let mut output = Vec::new();
    output.try_reserve_exact(capacity).ok()?;
    output.resize(capacity, 0);
    for rows in pages() {
        let mut builder = Builder::new(&mut output).ok()?;
        let arena = page::plain_line_arena_capacity(capacity, rows.len());
        // Page header plus aligned cached element views in the original admission check.
        admit(
            heap,
            crate::book_policy::xp_book_page_allocation(40, arena, 4, rows.len(), 36),
        )?;
        for (i, row) in rows.iter().enumerate() {
            if row.len == 0 {
                continue;
            }
            let bytes = row.span(text)?;
            // Source range and word overhead, TextBlock and the original 1 KiB allowance.
            admit(heap, bytes.len() * (8 + 12) + 96 + 1024)?;
            scratch.append(
                &mut builder,
                bytes,
                row.start,
                (i as i32 * height) as i16,
                &measure,
            )?;
        }
        append(view.pages, builder.finish().ok()?)?;
    }
    Some(())
}

impl DefinitionSession {
    #[inline(never)]
    pub(super) unsafe fn build_selection(
        &self,
        leaves: &XpEpubLeaves,
        fonts: abi::FontOwner,
        page: i32,
    ) -> Option<()> {
        #[cfg(feature = "app-test")]
        {
            // Synthetic session slots have no wrapped text. The payload oracle calls build directly.
            let _ = (leaves, fonts, page);
            None
        }
        #[cfg(not(feature = "app-test"))]
        {
            use super::super::section_owner::definition::{append_page, XP_HTML_STORAGE};
            use xp_core::textm::{self, native::Engine, MeasureMode};
            let settings = leaves.settings(fonts, true);
            let font = settings.font;
            let engine = Engine::new(crate::font_registry::xp_font_registry_provider(fonts.get()));
            let compression = crate::settings::xp_setting_line_compression(
                settings.font_family.len != 0,
                settings.line_spacing,
            );
            let height = textm::compressed_line_height(&engine.face(font), compression);
            build(
                (self.physical.selection_view)(self.payload.get()),
                page,
                height,
                self.physical.heap,
                |span| match span {
                    Some(bytes) => engine.advance(font, bytes, 0, 0, -1, MeasureMode::Layout),
                    None => textm::space_width(&mut engine.face(font), 0),
                },
                |pages, limit| (XP_HTML_STORAGE.reserve)(pages, limit),
                |pages, bytes| append_page(pages, bytes, 0).ok().map(|_| ()),
            )
        }
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// The payload oracle supplies live spans, a disjoint page sink and synchronous callbacks.
pub unsafe extern "C" fn xp_app_test_definition_selection(
    view: SelectionView,
    page: i32,
    height: i32,
    heap: unsafe extern "C" fn(*mut XpEpubHeap),
    append: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
) -> bool {
    build(
        view,
        page,
        height,
        heap,
        |span| {
            let Some(bytes) = span else { return 1 };
            let (mut pos, mut width) = (0, 0);
            while utf8::next(bytes, &mut pos).is_some() {
                width += 1;
            }
            width
        },
        |_, _| true,
        |pages, bytes| append(pages, bytes.as_ptr(), bytes.len()).then_some(()),
    )
    .is_some()
}
