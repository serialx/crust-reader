//! Release selection commits at each asset's closing brace, even if a later
//! chunk is incomplete. The first tag sets the target, the last tag is displayed.
#![forbid(unsafe_code)]

use crate::{
    json::reader::Kind,
    opds::{
        json::sax::{Events, Reader, TOKEN},
        Error,
    },
};

#[repr(C)]
pub struct Scratch {
    pub tag: [u8; 32],
    pub url: [u8; 512],
    pub pending: [u8; 512],
    pub token: [u8; TOKEN],
}

pub struct Release<'a> {
    reader: Reader<'a>,
    pub fields: Fields<'a>,
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Root,
    Assets,
    Asset,
}

#[derive(Default)]
enum Key {
    #[default]
    Other,
    Tag,
    Assets,
    Name,
    Url,
    Size,
}

pub struct Fields<'a> {
    pub tag: &'a mut [u8; 32],
    pub url: &'a mut [u8; 512],
    pub size: usize,
    pub has_tag: bool,
    pub found: bool,
    pub asset: [u8; 48],
    scope: Scope,
    depth: u8,
    key: Key,
    matches: bool,
    pending: &'a mut [u8; 512],
    pending_size: usize,
}

impl<'a> Release<'a> {
    pub fn new(scratch: &'a mut Scratch) -> Self {
        Self {
            reader: Reader::fixed(&mut scratch.token),
            fields: Fields {
                tag: &mut scratch.tag,
                url: &mut scratch.url,
                size: 0,
                has_tag: false,
                found: false,
                asset: [0; 48],
                scope: Scope::Root,
                depth: 0,
                key: Key::Other,
                matches: false,
                pending: &mut scratch.pending,
                pending_size: 0,
            },
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        // The SDK stops emitting after a syntax error but keeps earlier matches.
        let _ = self.reader.write(bytes, &mut self.fields);
    }
}

fn copy(dst: &mut [u8], bytes: &[u8]) {
    let n = bytes.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&bytes[..n]);
    dst[n] = 0;
}

// strtoul(..., 10) consumes the decimal prefix and saturates on overflow,
// including when the unsigned result would otherwise be negated.
fn size(bytes: &[u8]) -> usize {
    let digits = bytes.strip_prefix(b"-");
    let mut value = 0usize;
    for &b in digits.unwrap_or(bytes) {
        if !b.is_ascii_digit() {
            break;
        }
        let Some(n) = value
            .checked_mul(10)
            .and_then(|n| n.checked_add(usize::from(b - b'0')))
        else {
            return usize::MAX;
        };
        value = n;
    }
    if digits.is_some() {
        value.wrapping_neg()
    } else {
        value
    }
}

impl Events for Fields<'_> {
    fn open(&mut self, object: bool) {
        match self.scope {
            Scope::Root if !object && self.depth == 1 && matches!(self.key, Key::Assets) => {
                self.scope = Scope::Assets;
            }
            Scope::Assets if object => {
                self.scope = Scope::Asset;
                self.depth = 1;
                self.matches = false;
                self.pending[0] = 0;
                self.pending_size = 0;
            }
            Scope::Assets => return,
            _ => self.depth = self.depth.wrapping_add(1),
        }
        self.key = Key::Other;
    }

    fn close(&mut self, object: bool) -> Result<(), Error> {
        match self.scope {
            Scope::Root => self.depth = self.depth.saturating_sub(1),
            Scope::Assets if !object => self.scope = Scope::Root,
            Scope::Assets => {}
            Scope::Asset => {
                self.depth = self.depth.wrapping_sub(1);
                if object && self.depth == 0 {
                    if self.matches {
                        self.url.copy_from_slice(self.pending);
                        self.size = self.pending_size;
                        self.found = true;
                    }
                    self.scope = Scope::Assets;
                    self.depth = 1;
                }
                self.key = Key::Other;
            }
        }
        Ok(())
    }

    fn token(&mut self, kind: Kind, bytes: &[u8]) -> Result<(), Error> {
        if self.depth != 1 {
            return Ok(());
        }
        if kind == Kind::Key {
            self.key = match (self.scope, bytes) {
                (Scope::Root, b"tag_name") => Key::Tag,
                (Scope::Root, b"assets") => Key::Assets,
                (Scope::Asset, b"name") => Key::Name,
                (Scope::Asset, b"browser_download_url") => Key::Url,
                (Scope::Asset, b"size") => Key::Size,
                _ => Key::Other,
            };
            return Ok(());
        }
        match (core::mem::take(&mut self.key), kind) {
            (Key::Tag, Kind::String) => {
                self.has_tag = true;
                if bytes.len() < self.tag.len() && !bytes.contains(&0) {
                    copy(self.tag, bytes);
                } else {
                    self.tag[0] = 0;
                }
            }
            (Key::Name, Kind::String) => {
                self.matches = !bytes.is_empty()
                    && self.asset.get(bytes.len()) == Some(&0)
                    && self.asset.starts_with(bytes)
                    && !bytes.contains(&0);
            }
            (Key::Url, Kind::String) => copy(self.pending, bytes),
            (Key::Size, Kind::Number) => self.pending_size = size(bytes),
            _ => {}
        }
        Ok(())
    }
}
