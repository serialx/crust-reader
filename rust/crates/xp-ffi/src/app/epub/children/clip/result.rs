#![forbid(unsafe_code)]

use super::{abi, CStr, Vec, Word};
use crate::app::clippings::record::TEXT_MAX;

pub(crate) struct Selection {
    text: Vec<u8>,
    start: u32,
    end: u32,
    pages: [u8; 2],
    words: [u16; 2],
    count: u16,
    action: u8,
    reversed: bool,
}
impl Selection {
    // The owner lends each retained string by its visual index, even when
    // the source offsets require a different copy order.
    pub(super) fn from_words<'a>(
        words: &'a [Word],
        action: u8,
        reversed: bool,
        text_at: impl Fn(usize) -> &'a CStr,
    ) -> Option<Self> {
        let mut text = Vec::new();
        text.try_reserve_exact(TEXT_MAX + 1).ok()?;
        let mut order = Vec::new();
        order.try_reserve_exact(words.len()).ok()?;
        let (mut start, mut end) = (u32::MAX, 0);
        for (i, w) in words.iter().enumerate() {
            order.push(i as u16);
            start = start.min(w.startOffset);
            end = end.max(w.endOffset);
            if w.startOffset == u32::MAX {
                end = u32::MAX;
            }
        }
        if end == u32::MAX {
            start = end;
        } else {
            // Most ranges are already in source order. Equal offsets keep visual order.
            for i in 1..order.len() {
                let mut j = i;
                while j > 0
                    && words[order[j - 1] as usize].startOffset
                        > words[order[j] as usize].startOffset
                {
                    order.swap(j - 1, j);
                    j -= 1;
                }
            }
        }
        let mut previous: Option<&Word> = None;
        for i in order {
            let w = &words[i as usize];
            let mut bytes = text_at(i as usize).to_bytes();
            if let Some(rest) = bytes.strip_prefix(b"\xe2\x80\x83") {
                bytes = rest;
            }
            loop {
                match bytes {
                    [b' ' | b'\t' | b'\r' | b'\n', rest @ ..] | [0xc2, 0xa0, rest @ ..] => {
                        bytes = rest
                    }
                    _ => break,
                }
            }
            if w.discretionaryHyphen != 0 {
                bytes = bytes.strip_suffix(b"-").unwrap_or(bytes);
            }
            if let Some(p) = previous.filter(|_| !text.is_empty()) {
                let separated = if p.endOffset != u32::MAX && w.startOffset != u32::MAX {
                    w.startOffset > p.endOffset
                } else {
                    w.row != p.row || i32::from(w.x) > i32::from(p.x) + i32::from(p.width) + 2
                };
                if w.paragraphStart != 0 {
                    text.push(b'\n');
                } else if separated {
                    text.push(b' ');
                }
            }
            if text.len() + bytes.len() > TEXT_MAX {
                return None;
            }
            text.extend_from_slice(bytes);
            previous = Some(w);
        }
        text.push(0);
        let first = words.first()?;
        let last = words.last()?;
        Some(Self {
            text,
            start,
            end,
            pages: [first.pageOffset, last.pageOffset],
            words: [first.pageWordIndex, last.pageWordIndex],
            count: words.len() as u16,
            action,
            reversed,
        })
    }
    pub(in crate::app) fn wire(&self) -> abi::XpAppClipResult {
        abi::XpAppClipResult {
            text: abi::XpAppNativeText {
                bytes: abi::Text::from_terminated(&self.text),
                native_string: core::ptr::null(),
            },
            start_page_offset: self.pages[0].into(),
            end_page_offset: self.pages[1].into(),
            start_word: self.words[0],
            end_word: self.words[1],
            word_count: self.count,
            start_offset: self.start,
            end_offset: self.end,
            action: self.action,
            cursor_at_start: self.reversed as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &CStr, start: u32, end: u32) -> Word {
        Word {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            row: 0,
            pageOffset: 0,
            characterSpacing: 0,
            pageWordIndex: 0,
            reserved: 0,
            fontId: 0,
            startOffset: start,
            endOffset: end,
            text: text.as_ptr(),
            style: 0,
            paragraphStart: 0,
            isRtl: 0,
            discretionaryHyphen: 0,
        }
    }

    #[test]
    fn known_offsets_sort_logically_with_visual_ties_and_unknowns_keep_visual_order() {
        let text = [c"\u{2003}\t\u{a0}last", c"a", c"b"];
        let mut words = [
            word(text[0], 10, 14),
            word(text[1], 0, 1),
            word(text[2], 0, 1),
        ];
        let sorted = Selection::from_words(&words, 1, true, |i| text[i]).unwrap();
        assert_eq!(sorted.text, b"ab last\0");
        assert_eq!((sorted.start, sorted.end), (0, 14));
        assert_eq!(
            (sorted.wire().action, sorted.wire().cursor_at_start),
            (1, 1)
        );
        words[0].endOffset = u32::MAX;
        words[1].row = 1;
        let visual = Selection::from_words(&words, 0, false, |i| text[i]).unwrap();
        assert_eq!(visual.text, b"last ab\0");
        assert_eq!((visual.start, visual.end), (u32::MAX, u32::MAX));
    }

    #[test]
    fn text_limit_counts_separators_and_excludes_the_terminator() {
        let mut bytes = [b'x'; TEXT_MAX];
        bytes[TEXT_MAX - 1] = 0;
        let text = [CStr::from_bytes_with_nul(&bytes).unwrap(), c"y"];
        let mut words = [word(text[0], 0, 1), word(text[1], 1, 2)];
        let full = Selection::from_words(&words, 0, false, |i| text[i]).unwrap();
        assert_eq!(full.text.len(), TEXT_MAX + 1);
        words[1].paragraphStart = 1;
        assert!(Selection::from_words(&words, 0, false, |i| text[i]).is_none());
    }
}
