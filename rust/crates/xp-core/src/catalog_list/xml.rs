#![forbid(unsafe_code)]
//! CatalogList/XmlListParser. Element names ignore prefixes. Attribute names
//! are exact, and a child stops leading text capture for its parent.
use super::*;
use crate::opds::stream::{attr, Stream};
use crate::xml::{Event, Kind};

const MAX_FIELD: usize = 768;
const MAX_ITEMS: usize = 200;

#[derive(Default)]
pub struct Row {
    pub url: Vec<u8>,
    pub title: Vec<u8>,
    pub author: Vec<u8>,
    pub id: Vec<u8>,
    pub directory: bool,
}

impl Row {
    fn fields(&mut self) -> [&mut Vec<u8>; 4] {
        [
            &mut self.url,
            &mut self.title,
            &mut self.author,
            &mut self.id,
        ]
    }
}

pub struct Options<'a> {
    pub item: &'a [u8],
    pub container: &'a [u8],
    /// URL, title, author and ID, in SDK order.
    pub selectors: [&'a [u8]; 4],
    pub request: &'a [u8],
    pub skip_self: bool,
    pub resolve_urls: bool,
    pub extensions: &'a [&'a [u8]],
}

#[derive(Clone, Copy)]
enum Selector<'a> {
    Item(&'a [u8]),
    Descendant(&'a [u8], &'a [u8]),
    Text,
    Done,
}

impl<'a> Selector<'a> {
    fn parse(path: &'a [u8]) -> Self {
        if path.is_empty() {
            return Self::Done;
        }
        if let Some(name) = path.strip_prefix(b"@") {
            return Self::Item(name);
        }
        let mut parts = path.splitn(2, |&b| b == b'@');
        Self::Descendant(
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        )
    }
}

fn split_url(url: &[u8]) -> (&[u8], &[u8]) {
    let start = url
        .windows(3)
        .position(|w| w == b"://")
        .map_or(0, |n| n + 3);
    match url[start..].iter().position(|&b| b == b'/') {
        Some(n) => url.split_at(start + n),
        None => (url, b"/"),
    }
}

fn decode(mut path: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(path.len())?;
    while let Some((&c, rest)) = path.split_first() {
        path = rest;
        if c == b'%' && rest.len() >= 2 {
            if let (Some(h), Some(l)) = (
                (rest[0] as char).to_digit(16),
                (rest[1] as char).to_digit(16),
            ) {
                out.push((h * 16 + l) as u8);
                path = &rest[2..];
                continue;
            }
        }
        out.push(c);
    }
    Ok(out)
}

fn encode(url: &mut Vec<u8>, origin: &[u8], path: &[u8]) -> Result<(), Error> {
    const HEX: &[u8] = b"0123456789ABCDEF";
    // The SDK's strchr also accepts the terminating NUL.
    let literal = |c: u8| c.is_ascii_alphanumeric() || b"-_.~/\0".contains(&c);
    let n = path
        .iter()
        .map(|&c| if literal(c) { 1 } else { 3 })
        .sum::<usize>();
    url.clear();
    url.try_reserve_exact(origin.len() + n)?;
    url.extend_from_slice(origin);
    for &c in path {
        if literal(c) {
            url.push(c);
        } else {
            url.extend_from_slice(&[b'%', HEX[(c >> 4) as usize], HEX[(c & 15) as usize]]);
        }
    }
    Ok(())
}

fn trim_slashes(mut path: &[u8]) -> &[u8] {
    while path.len() > 1 && path.last() == Some(&b'/') {
        path = &path[..path.len() - 1];
    }
    path
}

pub struct List<'a, F> {
    stream: Stream,
    rows: Rows<'a, F>,
}

struct Rows<'a, F> {
    options: Options<'a>,
    origin: &'a [u8],
    request_path: Vec<u8>,
    selectors: [Selector<'a>; 4],
    depth: usize,
    item_depth: Option<usize>,
    parsed: usize,
    remaining: usize,
    row: Row,
    sink: F,
}

impl<'a, F: FnMut(Row) -> Result<(), Error>> List<'a, F> {
    pub fn new(options: Options<'a>, budget: usize, sink: F) -> Result<Self, Error> {
        let (origin, path) = split_url(options.request);
        Ok(Self {
            stream: Stream::default(),
            rows: Rows {
                options,
                origin,
                request_path: decode(path)?,
                selectors: [Selector::Done; 4],
                depth: 0,
                item_depth: None,
                parsed: 0,
                remaining: budget,
                row: Row::default(),
                sink,
            },
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.parse(bytes, false)
    }

    pub fn finish(mut self) -> Result<(), Error> {
        self.parse(&[], true)
    }

    fn parse(&mut self, bytes: &[u8], last: bool) -> Result<(), Error> {
        self.stream
            .run(bytes, last, |event, data| self.rows.event(event, data))
    }
}

impl<F: FnMut(Row) -> Result<(), Error>> Rows<'_, F> {
    fn event(&mut self, event: &Event<'_>, data: &[u8]) -> Result<(), Error> {
        if event.kind == Kind::Text {
            for (selector, field) in self.selectors.iter().zip(self.row.fields()) {
                if matches!(selector, Selector::Text) {
                    let n = data.len().min(MAX_FIELD - field.len());
                    field.try_reserve(n)?;
                    field.extend_from_slice(&data[..n]);
                }
            }
            return Ok(());
        }
        for selector in &mut self.selectors {
            if matches!(selector, Selector::Text) {
                *selector = Selector::Done;
            }
        }
        let name = data.rsplit(|&c| c == b':').next().unwrap_or_default();
        if event.kind == Kind::End {
            if self.item_depth == Some(self.depth) {
                self.item_depth = None;
                self.parsed += 1;
                self.complete()?;
            }
            self.depth -= 1;
            return Ok(());
        }

        self.depth += 1;
        if self.depth > 32 {
            return Err(Error::Invalid);
        }
        let opening = self.item_depth.is_none();
        if opening {
            if self.parsed == MAX_ITEMS || name != self.options.item {
                return Ok(());
            }
            self.item_depth = Some(self.depth);
            self.selectors = self.options.selectors.map(Selector::parse);
        } else if !self.options.container.is_empty() && name == self.options.container {
            self.row.directory = true;
        }

        for (selector, field) in self.selectors.iter_mut().zip(self.row.fields()) {
            let key = match *selector {
                Selector::Item(key) if opening => key,
                Selector::Descendant(element, key) if !opening && element == name => {
                    if key.is_empty() {
                        *selector = Selector::Text;
                        continue;
                    }
                    key
                }
                _ => continue,
            };
            *selector = Selector::Done;
            if let Some(value) = attr(event, key, false) {
                if value.len() > MAX_FIELD {
                    return Err(Error::Invalid);
                }
                assign(field, value, MAX_FIELD)?;
            }
        }
        Ok(())
    }

    fn complete(&mut self) -> Result<(), Error> {
        let mut row = core::mem::take(&mut self.row);
        for field in row.fields() {
            let space = |b: &u8| b" \t\r\n".contains(b);
            let start = field.iter().take_while(|b| space(b)).count();
            field.drain(..start);
            while field.last().is_some_and(space) {
                field.pop();
            }
        }
        if row.url.is_empty() {
            return Ok(());
        }
        let absolute = row.url.windows(3).any(|w| w == b"://");
        let mut path = decode(if absolute {
            split_url(&row.url).1
        } else {
            &row.url
        })?;
        if !absolute && !path.starts_with(b"/") {
            let n = self
                .request_path
                .iter()
                .rposition(|&c| c == b'/')
                .map_or(0, |i| i + 1);
            path.try_reserve_exact(n)?;
            path.resize(path.len() + n, 0);
            path.rotate_right(n);
            path[..n].copy_from_slice(&self.request_path[..n]);
        }
        let trimmed = trim_slashes(&path);
        if self.options.skip_self && trimmed == trim_slashes(&self.request_path) {
            return Ok(());
        }
        let extensions = self.options.extensions;
        if !row.directory
            && !extensions.is_empty()
            && !extensions.iter().any(|ext| {
                trimmed.len() >= ext.len()
                    && trimmed[trimmed.len() - ext.len()..].eq_ignore_ascii_case(ext)
            })
        {
            return Ok(());
        }
        if row.title.is_empty() {
            let title = trimmed.rsplit(|&b| b == b'/').next().unwrap_or_default();
            assign(&mut row.title, title, title.len())?;
        }
        if self.options.resolve_urls && !absolute {
            encode(&mut row.url, self.origin, &path)?;
        }
        for field in row.fields() {
            charge(&mut self.remaining, field.len())?;
        }
        (self.sink)(row)
    }
}
