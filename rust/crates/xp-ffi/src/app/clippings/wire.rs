extern crate alloc;

use super::{
    abi,
    clippings::record::{Record, TEXT_MAX},
    clippings_facade,
};
use crate::json::Value;
use alloc::vec::Vec;
use xp_core::json::{
    self,
    reader::{Error, Kind},
};

const CLIPPING_DEPTH_LIMIT: usize = 4;

fn cstr(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())]
}

struct Writer<'a> {
    output: &'a mut [u8],
    used: usize,
}
impl Writer<'_> {
    fn append(&mut self, bytes: &[u8]) -> Option<()> {
        self.output
            .get_mut(self.used..)?
            .get_mut(..bytes.len())?
            .copy_from_slice(bytes);
        self.used += bytes.len();
        Some(())
    }
    fn string(&mut self, bytes: &[u8], display: bool) -> Option<()> {
        let sink = |part: &[u8]| self.append(part).ok_or(());
        if display {
            json::write_display(cstr(bytes), sink)
        } else {
            json::write_string(cstr(bytes), sink)
        }
        .ok()
    }
    fn field(&mut self, key: &[u8], value: u32) -> Option<()> {
        self.append(key)?;
        self.append(json::number::integer(value.into(), &mut [0; 32]))
    }
    fn encode(&mut self, row: &Record, text: &[u8], deleted: bool) -> Option<()> {
        self.append(br#"{"items":[{"id":"#)?;
        self.string(&row.id, false)?;
        if deleted {
            self.field(br#","deleted":"#, 1)?;
        } else {
            self.field(br#","spine":"#, row.spine.into())?;
            self.field(br#","start_page":"#, row.start_page.into())?;
            self.field(br#","end_page":"#, row.end_page.into())?;
            self.field(br#","pages":"#, row.page_count.into())?;
            self.field(br#","start_word":"#, row.start_word.into())?;
            self.field(br#","end_word":"#, row.end_word.into())?;
            self.field(br#","words":"#, row.word_count.into())?;
            if row.paragraph != u16::MAX {
                self.field(br#","para":"#, row.paragraph.into())?;
            }
            self.append(br#","chapter":"#)?;
            self.string(&row.chapter, true)?;
            self.append(br#","text":"#)?;
            self.string(text, true)?;
            self.field(br#","created_at":"#, row.timestamp)?;
            self.field(br#","layout_signature":"#, row.signature)?;
            if row.start_offset != u32::MAX && row.end_offset != u32::MAX {
                self.field(br#","start_offset":"#, row.start_offset)?;
                self.field(br#","end_offset":"#, row.end_offset)?;
            }
        }
        self.append(b"}]}")
    }
}

#[no_mangle]
pub(super) unsafe extern "C" fn xp_clipping_json_upload(
    output: *mut u8,
    capacity: usize,
    row: &Record,
    text: abi::Text,
    deleted: bool,
) -> usize {
    let Some(text) = (unsafe { text.bytes() }) else {
        return 0;
    };
    let mut writer = Writer {
        output: unsafe { core::slice::from_raw_parts_mut(output, capacity) },
        used: 0,
    };
    writer.encode(row, text, deleted).map_or(0, |_| writer.used)
}

#[no_mangle]
pub(super) unsafe extern "C" fn xp_clipping_json_ack(input: abi::Text, upload: bool) -> bool {
    let Some(root) =
        (unsafe { input.bytes() }).and_then(|s| Value::parse(s, CLIPPING_DEPTH_LIMIT).ok())
    else {
        return false;
    };
    let (key, expected) = if upload {
        (b"accepted".as_slice(), 1)
    } else {
        (b"sync_version".as_slice(), 2)
    };
    use json::parse_number::Number;
    match root.member(key).coerced_number() {
        Some(Number::Unsigned(n)) => n == expected as u64,
        Some(Number::Signed(n)) => n == i64::from(expected),
        Some(Number::Float(n)) => n as i64 == i64::from(expected),
        Some(Number::Double(n)) => n as i64 == i64::from(expected),
        None => false,
    }
}

fn unsigned<T: TryFrom<u64>>(item: Value<'_>, key: &[u8]) -> Option<T> {
    item.member(key).uint()?.try_into().ok()
}

fn decode(item: Value<'_>) -> Option<(Record, Vec<u8>, bool)> {
    let mut row = Record::default();
    let mut len = 0;
    item.member(b"id")
        .text(|p| {
            if p.len() != 1 || !(b'!'..=b'~').contains(&p[0]) || len >= row.id.len() - 1 {
                return Err(Error::Sink);
            }
            row.id[len] = p[0];
            len += 1;
            Ok(())
        })
        .ok()?;
    if len == 0 {
        return None;
    }
    match item.member(b"deleted").uint()? {
        1 => return Some((row, Vec::new(), true)),
        0 => {}
        _ => return None,
    }
    row.revision = unsigned(item, b"revision")?;
    row.spine = unsigned(item, b"spine")?;
    row.start_page = unsigned(item, b"start_page")?;
    row.end_page = unsigned(item, b"end_page")?;
    row.page_count = unsigned(item, b"pages")?;
    row.start_word = unsigned(item, b"start_word")?;
    row.end_word = unsigned(item, b"end_word")?;
    row.word_count = unsigned(item, b"words")?;
    row.timestamp = unsigned(item, b"created_at")?;
    row.signature = unsigned(item, b"layout_signature")?;
    row.pending = 0;
    if item.member(b"para").kind != Kind::Null {
        row.paragraph = unsigned(item, b"para")?;
    }
    if item.member(b"start_offset").kind != Kind::Null
        || item.member(b"end_offset").kind != Kind::Null
    {
        row.start_offset = unsigned(item, b"start_offset")?;
        row.end_offset = unsigned(item, b"end_offset")?;
        if row.end_offset == u32::MAX || row.start_offset >= row.end_offset {
            return None;
        }
    }
    let chapter = item.member(b"chapter");
    if chapter.kind == Kind::String {
        let mut at = 0;
        let mut full = false;
        chapter
            .text(|p| {
                if p == [0] || at + p.len() >= row.chapter.len() {
                    full = true;
                }
                if !full {
                    row.chapter[at..at + p.len()].copy_from_slice(p);
                    at += p.len();
                }
                Ok(())
            })
            .ok()?;
    }
    let quote = item.member(b"text");
    let mut text = Vec::new();
    text.try_reserve_exact(quote.bytes.len().saturating_sub(2).min(TEXT_MAX))
        .ok()?;
    quote
        .text(|p| {
            if text.len() + p.len() > TEXT_MAX || p.contains(&0) {
                return Err(Error::Sink);
            }
            text.extend_from_slice(p);
            Ok(())
        })
        .ok()?;
    if text.is_empty() {
        return None;
    }
    row.text_length = text.len() as u16;
    Some((row, text, false))
}

#[no_mangle]
pub(super) unsafe extern "C" fn xp_clipping_json_page(
    input: abi::Text,
    cursor: &mut u64,
    more: &mut bool,
) -> bool {
    let Some(root) =
        (unsafe { input.bytes() }).and_then(|s| Value::parse(s, CLIPPING_DEPTH_LIMIT).ok())
    else {
        return false;
    };
    let Some(next) = root.member(b"cursor").uint() else {
        return false;
    };
    let Kind::Bool(has_more) = root.member(b"more").kind else {
        return false;
    };
    let items = root.member(b"items");
    if items.kind != Kind::Array || next < *cursor {
        return false;
    }
    let mut iter = items.elements();
    if let Some(item) = iter.next() {
        if next <= *cursor || iter.next().is_some() {
            return false;
        }
        let Some((row, text, deleted)) = decode(item) else {
            return false;
        };
        if !clippings_facade::with(|s| s.apply_remote(row, &text, deleted)).unwrap_or(false) {
            return false;
        }
    } else if has_more {
        return false;
    }
    *cursor = next;
    *more = has_more;
    true
}
