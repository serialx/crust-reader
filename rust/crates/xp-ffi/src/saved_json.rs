#![forbid(unsafe_code)]
//! Old persistence writers emitted card bytes verbatim in specific string fields.
use crate::json::{Select, Value};
use xp_core::json::reader::{self, Error, Kind, StringPolicy, Visitor, MAX_DEPTH};

// Each empty component is one array index. All object keys are literal.
pub(crate) type Path = &'static [&'static [u8]];
pub(crate) const BOOKMARKS: &[Path] = &[
    &[b"bookmarks", b"", b"xpath"],
    &[b"bookmarks", b"", b"summary"],
    &[b"bookmarks", b"", b"name"],
];

struct Fields<'a> {
    paths: &'a [Path],
    select: Select<'static>,
    levels: [u32; MAX_DEPTH],
    depth: usize,
    key: [u8; 32],
    key_len: usize,
    reading_key: bool,
    objects: u16,
}
impl Visitor for Fields<'_> {
    fn begin(&mut self, kind: Kind, start: usize) -> Result<StringPolicy, Error> {
        self.select.begin(kind, start)?;
        if kind == Kind::Key {
            self.key_len = 0;
            self.reading_key = true;
            return Ok(StringPolicy {
                retained: true,
                ..StringPolicy::default()
            });
        }
        let mut matched = 0;
        let mut allow = false;
        if self.depth == 0 {
            if kind == Kind::Object {
                matched = (1 << self.paths.len()) - 1;
            }
        } else {
            let parent = self.levels[self.depth - 1];
            let object = self.objects & (1 << (self.depth - 1)) != 0;
            for (i, path) in self.paths.iter().enumerate() {
                if parent & (1 << i) == 0 {
                    continue;
                }
                let Some(&part) = path.get(self.depth - 1) else {
                    continue;
                };
                if object {
                    if part.is_empty() || self.key.get(..self.key_len) != Some(part) {
                        continue;
                    }
                } else if !part.is_empty() {
                    continue;
                }
                if self.depth == path.len() {
                    allow |= kind == Kind::String;
                } else {
                    matched |= 1 << i;
                }
            }
        }
        if matches!(kind, Kind::Object | Kind::Array) {
            if self.depth == MAX_DEPTH {
                return Err(Error::Depth);
            }
            let bit = 1 << self.depth;
            if kind == Kind::Object {
                self.objects |= bit;
            } else {
                self.objects &= !bit;
            }
            self.levels[self.depth] = matched;
            self.depth += 1;
        }
        Ok(StringPolicy {
            raw_controls: allow,
            non_utf8: allow,
            retained: true,
        })
    }
    fn text(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.reading_key {
            let end = self.key_len.saturating_add(bytes.len());
            if let Some(dst) = self.key.get_mut(self.key_len..end) {
                dst.copy_from_slice(bytes);
            }
            self.key_len = end;
        }
        self.select.text(bytes)
    }
    fn end(&mut self, kind: Kind, end: usize) -> Result<(), Error> {
        if kind == Kind::Key {
            self.reading_key = false;
        }
        if matches!(kind, Kind::Object | Kind::Array) {
            self.depth -= 1;
        }
        self.select.end(kind, end)
    }
}

pub(crate) fn parse<'a>(raw: &'a [u8], paths: &[Path]) -> Result<Value<'a>, Error> {
    match Value::parse(raw, MAX_DEPTH) {
        Ok(root) => return Ok(root),
        Err(Error::Syntax | Error::Incomplete) if !paths.is_empty() => {}
        Err(error) => return Err(error),
    }
    debug_assert!(paths.len() < 32);
    let mut visit = Fields {
        paths,
        select: Select::default(),
        levels: [0; MAX_DEPTH],
        depth: 0,
        key: [0; 32],
        key_len: 0,
        reading_key: false,
        objects: 0,
    };
    reader::document(reader::SliceLexer::new(raw), MAX_DEPTH, &mut visit)?;
    let root = Value {
        legacy_strings: true,
        ..Value::from_span(raw, visit.select.result)
    };
    root.check_pool_limit()?;
    Ok(root)
}

pub(crate) fn store_paths(name: &[u8]) -> &'static [Path] {
    match name {
        b"state.json" => &[&[b"openEpubPath"]],
        b"recent.json" => &[
            &[b"books", b"", b"path"],
            &[b"books", b"", b"title"],
            &[b"books", b"", b"author"],
            &[b"books", b"", b"coverBmpPath"],
        ],
        b"wifi.json" => &[&[b"lastConnectedSsid"], &[b"credentials", b"", b"ssid"]],
        b"opds.json" => &[
            &[b"servers", b"", b"name"],
            &[b"servers", b"", b"url"],
            &[b"servers", b"", b"username"],
            &[b"servers", b"", b"headers", b"", b"name"],
        ],
        b"opds_tokens.json" => &[&[b"tokens", b"", b"url"], &[b"tokens", b"", b"refresh_url"]],
        b"lcp_passphrases.json" => &[&[b"passphrases", b"", b"provider"]],
        b"lcp_device.json" => &[&[b"device_id"]],
        b"koreader.json" => &[&[b"username"], &[b"serverUrl"], &[b"headers", b"", b"name"]],
        b"settings.json" => &[
            // Firmware 1.1.1 stored OPDS identity directly in settings.json.
            &[b"opdsServerUrl"],
            &[b"opdsUsername"],
            &[b"opdsDownloadFolder"],
            &[b"sdFontFamilyName"],
            &[b"dictionaryName"],
            &[b"blePeerAddr"],
            &[b"blePeerName"],
            &[b"bleRemotes", b"", b"addr"],
        ],
        _ => &[],
    }
}
