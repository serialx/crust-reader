#![forbid(unsafe_code)]
use super::alloc::vec::Vec;
use super::{Error, Record, Text};
use crate::{json::Value, saved_json};
use xp_core::json::{
    parse_number,
    reader::{Error as JsonError, Kind},
};

fn error(e: JsonError) -> Error {
    match e {
        JsonError::Incomplete => Error::IncompleteInput,
        JsonError::Syntax => Error::InvalidInput,
        JsonError::Depth => Error::TooDeep,
        JsonError::Limit | JsonError::Sink => Error::Allocation,
    }
}

// The final name storage supplies its own allocator. R2's moved keyboard block
// can implement this directly; no conversion to Vec or alternate name cache.
pub trait Name: AsRef<[u8]> + Sized {
    fn read(length: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, Error>;
}
impl Name for Text {
    fn read(length: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, Error> {
        Text::read(length, fill).map_err(|_| Error::Allocation)
    }
}
impl Name for Vec<u8> {
    fn read(length: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length)
            .map_err(|_| Error::Allocation)?;
        bytes.resize(length, 0);
        fill(&mut bytes);
        Ok(bytes)
    }
}

pub fn decode<N: Name>(bytes: &[u8]) -> Result<Vec<Record<N>>, Error> {
    if bytes
        .iter()
        .all(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
    {
        return Err(Error::EmptyInput);
    }
    let root = saved_json::parse(bytes, saved_json::BOOKMARKS).map_err(error)?;
    let array = root.member(b"bookmarks");
    let count = array.elements().count();
    let mut records = Vec::new();
    records
        .try_reserve_exact(count)
        .map_err(|_| Error::Allocation)?;
    for object in array.elements() {
        let xpath = text(object.member(b"xpath"))?;
        let raw: Text = text(object.member(b"summary"))?;
        let bytes = raw.bytes();
        let summary = if core::str::from_utf8(bytes).is_ok() {
            raw
        } else {
            let cap = if bytes.len() == 72 {
                72
            } else {
                xp_core::utf8::display_text_size(bytes)
            };
            // Only a released, exactly full 72-byte summary could have a clipped tail.
            if cap == 72 && bytes.len() == 72 {
                let mut fixed = [0; 72];
                let size = xp_core::utf8::display_prefix(bytes, &mut fixed, true);
                Text::copy(&fixed[..size]).map_err(|_| Error::Allocation)?
            } else {
                <Text as Name>::read(cap, |out| {
                    xp_core::utf8::display_prefix(bytes, out, false);
                })?
            }
        };
        let name = display_name(object.member(b"name"))?;
        let percentage = number(object.member(b"percentage")).map_or(0.0, |n| n.percentage());
        let spine = unsigned(object.member(b"si"), u16::MAX.into()) as u16;
        let page_count = unsigned(object.member(b"pc"), u16::MAX.into()) as u16;
        let page = unsigned(object.member(b"pp"), u16::MAX.into()) as u16;
        let offset = object.member(b"vo");
        let visible_offset = (offset.kind != Kind::Null).then(|| unsigned(offset, u32::MAX));
        records.push(Record {
            xpath,
            summary,
            name,
            percentage,
            spine,
            page_count,
            page,
            visible_offset,
        });
    }
    Ok(records)
}

fn display_name<N: Name>(value: Value<'_>) -> Result<N, Error> {
    if value.kind != Kind::String {
        return N::read(0, |_| {});
    }
    let mut raw = [0; 128];
    let mut used = 0;
    let mut ended = false;
    value
        .text(|part| {
            for &byte in part {
                ended |= byte == 0;
                if !ended && used < raw.len() {
                    raw[used] = byte;
                    used += 1;
                }
            }
            Ok(())
        })
        .map_err(error)?;
    let mut display = [0; 128];
    let size = xp_core::utf8::display_prefix(&raw[..used], &mut display, used == raw.len());
    N::read(size, |out| out.copy_from_slice(&display[..size]))
}

fn text<N: Name>(value: Value<'_>) -> Result<N, Error> {
    if value.kind != Kind::String {
        return N::read(0, |_| {});
    }
    let mut length = 0;
    value.cstring(|part| length += part.len()).map_err(error)?;
    N::read(length, |output| {
        let mut at = 0;
        value
            .cstring(|part| {
                output[at..at + part.len()].copy_from_slice(part);
                at += part.len();
            })
            .expect("validated bookmark string");
    })
}

fn number(value: Value<'_>) -> Option<parse_number::Number> {
    if value.kind == Kind::Number {
        value.coerced_number()
    } else {
        None
    }
}
fn unsigned(value: Value<'_>, maximum: u32) -> u32 {
    number(value).map_or(0, |n| n.unsigned(maximum))
}
