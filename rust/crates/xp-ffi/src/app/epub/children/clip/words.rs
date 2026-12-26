use super::super::owned::Fixed;
use super::{abi, Clip, Pages, Vec, Word, PAGE_WINDOW};
use core::fmt::Write;
#[cfg(not(feature = "app-test"))]
use xp_core::page::Line;

#[cfg(not(feature = "app-test"))]
unsafe fn prewarm(line: &Line<'_>, owner: abi::FontOwner, font: i32) {
    let mut styles = 0;
    for i in 0..line.count {
        styles |= 1 << (line.word(i, font).unwrap().style & 3);
    }
    let first = line.word(0, font).unwrap().text.as_ptr();
    let last = line.word(line.count - 1, font).unwrap().text;
    let span = xp_layout::para::paragraph::Span {
        data: first,
        len: (last.as_ptr_range().end.offset_from(first) + 1) as u32,
    };
    crate::font_sd::xp_sd_font_prepare_spans(
        owner.get().cast_mut(),
        font,
        &span,
        1,
        0,
        0,
        styles,
        0,
    );
}

#[inline(never)]
pub(super) unsafe fn extract(
    clip: &Clip,
    resources: &abi::Resources,
    font: i32,
    words: &mut Vec<Word>,
) -> bool {
    let args = &clip.args;
    let leaves = clip.leaves;
    let definition = matches!(clip.pages, Pages::Definition { .. });
    let mut capacity = 0usize;
    for i in 0..if definition { PAGE_WINDOW } else { 1 } {
        let Some(page) = clip.pages.get(i) else { break };
        for index in 0..page.element_count() {
            capacity += usize::from(page.element(index).words);
        }
    }
    if definition {
        let mut heap = crate::app::epub::abi::XpEpubHeap {
            free_bytes: 0,
            largest_block: 0,
        };
        (leaves.child_selection_physical.definition.heap)(&mut heap);
        let bytes = capacity * core::mem::size_of::<Word>();
        if capacity > u16::MAX as usize
            || (heap.largest_block as usize) < bytes
            || (heap.free_bytes as usize) < bytes + 8192
        {
            let mut text = Fixed::<80>::new();
            let _ = write!(text, "Low heap for selection ({bytes} bytes)");
            leaves.log_line(1, abi::Text::from_bytes(b"DICT"), text.wire());
            return false;
        }
    } else {
        capacity = (capacity + 10).clamp(240, u16::MAX as usize);
    }
    if words.try_reserve_exact(capacity).is_err() {
        let mut text = Fixed::<80>::new();
        let _ = write!(
            text,
            "OOM: selection words ({} bytes)",
            capacity * core::mem::size_of::<Word>()
        );
        leaves.log_line(1, abi::Text::from_bytes(b"CLIP"), text.wire());
        return false;
    }
    let owner = resources.font_owner;
    #[cfg(not(feature = "app-test"))]
    let sd = crate::font_sd::control(owner.get().cast())
        .face(font)
        .is_some();

    let mut row = 0;
    let mut paragraph = false;
    for page_offset in 0..PAGE_WINDOW {
        let Some(page) = clip.pages.get(page_offset) else {
            break;
        };
        let mut page_word = 0u16;
        for element in 0..page.element_count() {
            let pos = page.element(element);
            if pos.tag != 1 {
                continue;
            }
            let line = page.line(element);
            #[cfg(not(feature = "app-test"))]
            if sd && line.count != 0 {
                prewarm(&line, owner, font);
            }
            let style = line.block_style().unwrap();
            let rtl = style.values[12] != 0;
            let tracking = style.values[14] as i8;
            let base = page.line_font(leaves, owner, element, font);
            let ruby = page.ruby_shift(leaves, owner, element, base);
            let start = words.len();
            let remaining = capacity - start;
            let mut count = 0;
            for index in 0..line.count {
                let w = line.word(index, font).unwrap();
                paragraph |= w.starts_paragraph;
                if !w.text.iter().take_while(|b| **b != 0).any(|b| *b > b' ') {
                    continue;
                }
                let face = leaves.font_ready(owner, w.font, font);
                let style = w.style & !4;
                let mut width = leaves.font_text_advance(
                    owner,
                    abi::Text::from_bytes(w.text),
                    face,
                    style,
                    tracking,
                );
                if width <= 0 {
                    continue;
                }
                if index + 1 < line.count {
                    let dx = i32::from(line.word(index + 1, font).unwrap().x) - i32::from(w.x);
                    if dx > 0 {
                        width = width.min(dx);
                    }
                }
                if !rtl && count == remaining {
                    break;
                }
                let word = Word {
                    x: (args.left + pos.x + i32::from(w.x)) as i16,
                    y: (args.top
                        + pos.y
                        + ruby
                        + page.word_y_offset(leaves, owner, element, index, font))
                        as i16,
                    width: width as i16,
                    height: resources.line_height(face) as i16,
                    row,
                    pageOffset: page_offset as u8,
                    characterSpacing: tracking,
                    pageWordIndex: page_word,
                    reserved: 0,
                    fontId: face,
                    startOffset: w.source_start,
                    endOffset: w.source_end,
                    text: w.text.as_ptr().cast(),
                    style,
                    paragraphStart: 0,
                    isRtl: rtl as u8,
                    discretionaryHyphen: w.discretionary_hyphen as u8,
                };
                page_word = page_word.wrapping_add(1);
                if count < remaining {
                    words.push(word);
                } else {
                    words[start + count % remaining] = word;
                }
                count += 1;
            }
            let stored = &mut words[start..];
            if stored.is_empty() {
                continue;
            }
            if rtl {
                if count > remaining {
                    stored.rotate_left(count % remaining);
                }
                stored.reverse();
            }
            if paragraph {
                stored
                    .iter_mut()
                    .min_by_key(|w| w.startOffset)
                    .unwrap()
                    .paragraphStart = 1;
                paragraph = false;
            }
            row += 1;
            if !definition && words.len() == capacity {
                let mut text = Fixed::<112>::new();
                let _ = write!(
                    text,
                    "Selectable word cap hit ({capacity}); multi-page selection was truncated"
                );
                leaves.log_line(1, abi::Text::from_bytes(b"CLIP"), text.wire());
                return true;
            }
        }
    }
    true
}
