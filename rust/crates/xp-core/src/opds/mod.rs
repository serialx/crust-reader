#![deny(unsafe_code)]
//! Shared OPDS document storage and streaming boundary. Text limits are byte
//! limits, including when truncation cuts a multibyte character.
extern crate alloc;
pub mod atom;
pub mod browse;
pub mod search;
pub(crate) mod stream;
use alloc::vec::Vec;
pub mod auth;
pub mod client;

pub mod json;
pub mod license;

pub const MAX_ENTRIES: usize = 62;
pub const MAX_FACETS: usize = 24;
pub const MAX_TITLE: usize = 160;
pub const MAX_AUTHOR: usize = 120;
pub const MAX_ID: usize = 128;
pub const MAX_HREF: usize = 768;
pub const MAX_DESCRIPTION: usize = 500;
pub const SEE_ALL_ID: &[u8] = b"opds:group-self";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Allocation,
    Invalid,
}

impl From<alloc::collections::TryReserveError> for Error {
    fn from(_: alloc::collections::TryReserveError) -> Self {
        Self::Allocation
    }
}

pub fn assign(out: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), Error> {
    let bytes = &bytes[..bytes.len().min(limit)];
    out.clear();
    out.try_reserve(bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}

pub fn contains(value: &[u8], part: &[u8]) -> bool {
    part.is_empty() || value.windows(part.len()).any(|s| s == part)
}

/// OpdsEntry.h checks URI fragments in this order before the short names.
pub fn acquisition_rank(rel: &[u8]) -> i8 {
    if contains(rel, b"opds-spec.org/acquisition") {
        for (suffix, rank) in [
            (&b"/open-access"[..], 3),
            (b"/sample", -1),
            (b"/buy", 0),
            (b"/borrow", 1),
            (b"/subscribe", 1),
        ] {
            if contains(rel, suffix) {
                return rank;
            }
        }
        return 2;
    }
    match rel {
        b"download" | b"open-access" => 3,
        b"acquisition" => 2,
        b"borrow" | b"subscribe" => 1,
        b"buy" => 0,
        _ => -1,
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Navigation,
    Book,
}

/// An unfinished row can reuse its scratch across repeated attributes and
/// discarded entries. Only committed fields occupy the feed arena.
#[derive(Clone, Copy, Debug, Default)]
pub struct Entry<T = Span> {
    pub kind: Kind,
    pub purchase: bool,
    pub indirect: bool,
    pub lcp_license: bool,
    pub title: T,
    pub author: T,
    pub href: T,
    pub id: T,
    pub heading: T,
    pub detail: T,
    pub self_href: T,
    pub description: T,
    pub cover_href: T,
}

pub type Draft = Entry<Vec<u8>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    page: u16,
    start: u16,
    len: u16,
}

impl Span {
    pub fn is_empty(self) -> bool {
        self.len == 0
    }
}

// Keep fields contiguous without requiring a single TLS-time allocation
// for a whole feed. No field crosses a page boundary.
const PAGE: usize = 2048;
#[derive(Default)]
pub struct Arena {
    pages: Vec<Vec<u8>>,
}
impl Arena {
    fn reserve(&mut self, size: usize) -> Result<(), Error> {
        if self
            .pages
            .last()
            .is_some_and(|p| p.capacity() - p.len() >= size)
        {
            return Ok(());
        }
        self.pages.try_reserve(1)?;
        let mut page = Vec::new();
        // Large rows would strand up to a URL's worth of space on every
        // page. Give them a single exact extent, still smaller than 4 KiB.
        let capacity = if size > PAGE / 2 { size } else { PAGE };
        page.try_reserve_exact(capacity)?;
        self.pages.push(page);
        Ok(())
    }

    pub fn store(&mut self, bytes: &[u8]) -> Result<Span, Error> {
        if bytes.is_empty() {
            return Ok(Span::default());
        }
        if bytes.len() > PAGE {
            return Err(Error::Invalid);
        }
        // Each field keeps a trailing NUL outside its span, so the device
        // can lend row text to the renderer as C strings.
        self.reserve(bytes.len() + 1)?;
        let page = u16::try_from(self.pages.len() - 1).map_err(|_| Error::Allocation)?;
        let block = &mut self.pages[page as usize];
        let start = block.len() as u16;
        block.extend_from_slice(bytes);
        block.push(0);
        Ok(Span {
            page,
            start,
            len: bytes.len() as u16,
        })
    }
    pub fn get(&self, span: Span) -> &[u8] {
        let start = span.start as usize;
        self.pages
            .get(span.page as usize)
            .and_then(|page| page.get(start..start + span.len as usize))
            .unwrap_or_default()
    }
    /// The field as a NUL-terminated string, or null when it is empty.
    pub fn c_str(&self, span: Span) -> *const core::ffi::c_char {
        let bytes = self.get(span);
        if bytes.is_empty() {
            core::ptr::null()
        } else {
            bytes.as_ptr().cast()
        }
    }
    pub fn entry(&mut self, row: &Draft) -> Result<Entry, Error> {
        fn clip(bytes: &[u8], cap: usize) -> &[u8] {
            &bytes[..bytes.len().min(cap)]
        }
        let title = clip(&row.title, MAX_TITLE);
        let author = clip(&row.author, MAX_AUTHOR);
        let href = clip(&row.href, MAX_HREF);
        let id = clip(&row.id, MAX_ID);
        let heading = clip(&row.heading, MAX_TITLE);
        let detail = clip(&row.detail, 16 + 1 + 8);
        let self_href = clip(&row.self_href, MAX_HREF);
        let description = clip(&row.description, MAX_DESCRIPTION);
        let cover_href = clip(&row.cover_href, MAX_HREF);
        let size = title.len()
            + author.len()
            + href.len()
            + id.len()
            + heading.len()
            + detail.len()
            + self_href.len()
            + description.len()
            + cover_href.len()
            + 9;
        if size > PAGE / 2 {
            self.reserve(size)?;
        }
        Ok(Entry {
            kind: row.kind,
            purchase: row.purchase,
            indirect: row.indirect,
            lcp_license: row.lcp_license,
            title: self.store(title)?,
            author: self.store(author)?,
            href: self.store(href)?,
            id: self.store(id)?,
            heading: self.store(heading)?,
            detail: self.store(detail)?,
            self_href: self.store(self_href)?,
            description: self.store(description)?,
            cover_href: self.store(cover_href)?,
        })
    }
}

/// Match the SDK's admission threshold even though a Rust row is smaller.
/// OpdsEntry is 228 bytes on C3. Pass zero for PSRAM where malloc cannot use it.
#[derive(Clone, Copy)]
pub struct Blocks {
    pub internal: usize,
    pub psram: usize,
}
impl Blocks {
    pub const HOST: Self = Self {
        internal: usize::MAX,
        psram: 0,
    };
    fn fitting(self, cap: usize) -> usize {
        cap.min(self.internal.max(self.psram).saturating_sub(4096) / 228)
    }
}

#[derive(Default)]
pub struct Feed {
    pub arena: Arena,
    pub entries: Vec<Entry>,
    pub facets: Vec<Entry>,
    pub entry_limit: usize,
    pub omitted: usize,
    pub facets_truncated: bool,
    pub total_unknown: bool,
    pub title: Vec<u8>,
    pub search_template: Vec<u8>,
    pub search_description: Vec<u8>,
    pub next: Vec<u8>,
    pub previous: Vec<u8>,
    pub first: Vec<u8>,
    pub last: Vec<u8>,
    pub shelf: Vec<u8>,
    pub wishlist: Vec<u8>,
    pub history: Vec<u8>,
    pub current_page: i32,
    pub page_count: i32,
}
impl Feed {
    pub fn new(blocks: Blocks) -> Result<Self, Error> {
        let capacity = blocks.fitting(MAX_ENTRIES + 2);
        if capacity < 8 {
            return Err(Error::Allocation);
        }
        let mut feed = Self::default();
        feed.entries.try_reserve_exact(capacity)?;
        feed.entry_limit = capacity - 2;
        Ok(feed)
    }
    pub fn push(&mut self, row: &Draft) -> Result<(), Error> {
        if self.entries.len() >= self.entry_limit {
            self.omitted += 1;
        } else {
            self.entries.try_reserve(1)?;
            self.entries.push(self.arena.entry(row)?);
        }
        Ok(())
    }
    /// Sample largest blocks lazily at the first facet, just as for the SDK.
    pub fn facet_room(&mut self, blocks: Blocks) -> Result<bool, Error> {
        self.facet_room_with(|| blocks)
    }

    fn facet_room_with(&mut self, blocks: impl FnOnce() -> Blocks) -> Result<bool, Error> {
        if self.facets.capacity() == 0 {
            self.facets
                .try_reserve_exact(blocks().fitting(MAX_FACETS))?;
        }
        let room = self.facets.len() < self.facets.capacity().min(MAX_FACETS);
        self.facets_truncated |= !room;
        Ok(room)
    }
    pub fn truncated(&self) -> bool {
        self.facets_truncated || self.omitted != 0
    }
    pub fn truncated_entry_total(&self) -> usize {
        if self.omitted == 0 || self.total_unknown {
            0
        } else {
            self.entry_limit + self.omitted
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Atom,
    Json,
}

#[derive(Default)]
pub struct Sniffer {
    bom: usize,
    format: Option<Format>,
}
impl Sniffer {
    /// The returned slice includes the deciding byte. Once selected all
    /// subsequent input (including whitespace) goes to the same consumer.
    pub fn select<'a>(&mut self, mut bytes: &'a [u8]) -> Option<(Format, &'a [u8])> {
        if let Some(format) = self.format {
            return Some((format, bytes));
        }
        while let Some((&first, rest)) = bytes.split_first() {
            if b"\xef\xbb\xbf".get(self.bom) == Some(&first) {
                self.bom += 1;
            } else if !matches!(first, b' ' | 9..=13) {
                let format = if first == b'{' {
                    Format::Json
                } else {
                    Format::Atom
                };
                self.format = Some(format);
                return Some((format, bytes));
            }
            bytes = rest;
        }
        None
    }
}

/// One backend per response. Drop and start afresh on authentication retry.
/// Completed rows remain readable on parse error for the compatibility oracle.
pub trait Consumer {
    fn write(&mut self, input: &[u8]) -> Result<(), Error>;
    fn finish(&mut self) -> Result<(), Error>;
    fn feed(&self) -> &Feed;
    fn into_feed(self) -> Feed;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sdk_reservation_and_offsets() {
        let blocks = |n: usize| Blocks {
            internal: 4096 + n * 228,
            psram: 0,
        };
        assert!(matches!(Feed::new(blocks(7)), Err(Error::Allocation)));
        let mut feed = Feed::new(blocks(8)).unwrap();
        let draft = Draft {
            href: alloc::vec![b'a'; 900],
            ..Draft::default()
        };
        for _ in 0..7 {
            feed.push(&draft).unwrap();
        }
        assert_eq!(feed.entries.len(), 6);
        assert_eq!(feed.truncated_entry_total(), 7);
        for e in feed.entries {
            assert_eq!(feed.arena.get(e.href), &[b'a'; MAX_HREF]);
        }
        assert_eq!(
            Feed::new(Blocks {
                internal: 0,
                psram: 4096 + 64 * 228
            })
            .unwrap()
            .entry_limit,
            62
        );
    }
    #[test]
    fn every_sdk_admission_boundary() {
        for n in 0usize..=65 {
            for delta in [0, 227] {
                let bytes = 4096 + 228 * n + delta;
                for blocks in [
                    Blocks {
                        internal: bytes,
                        psram: 0,
                    },
                    Blocks {
                        internal: 0,
                        psram: bytes,
                    },
                ] {
                    match Feed::new(blocks) {
                        Ok(feed) => assert_eq!(feed.entry_limit, n.min(64) - 2),
                        Err(err) => assert!(n < 8 && err == Error::Allocation),
                    }
                    let mut feed = Feed::new(Blocks::HOST).unwrap();
                    for _ in 0..n.min(MAX_FACETS) {
                        assert!(feed.facet_room(blocks).unwrap());
                        feed.facets.push(Entry::default());
                    }
                    assert!(!feed.facet_room(blocks).unwrap());
                    assert!(feed.truncated());
                    assert_eq!(feed.truncated_entry_total(), 0);
                }
            }
        }
    }

    #[test]
    fn large_rows_use_one_extent_and_preserve_prior_fields() {
        let mut feed = Feed::new(Blocks::HOST).unwrap();
        let bytes = || alloc::vec![b'a'; MAX_HREF + 1];
        let draft = Draft {
            title: bytes(),
            author: bytes(),
            href: bytes(),
            id: bytes(),
            heading: bytes(),
            detail: bytes(),
            self_href: bytes(),
            description: bytes(),
            cover_href: bytes(),
            ..Draft::default()
        };
        for _ in 0..MAX_ENTRIES {
            feed.push(&draft).unwrap();
        }
        assert_eq!(feed.arena.pages.len(), MAX_ENTRIES);
        for row in feed.entries {
            for (span, limit) in [
                (row.title, 160),
                (row.author, 120),
                (row.href, 768),
                (row.id, 128),
                (row.heading, 160),
                (row.detail, 25),
                (row.self_href, 768),
                (row.description, 500),
                (row.cover_href, 768),
            ] {
                assert_eq!(feed.arena.get(span), &draft.href[..limit]);
            }
        }
    }

    #[test]
    fn ranks_and_split_bom() {
        for (r, n) in [
            (&b"open-access"[..], 3),
            (b"acquisition", 2),
            (b"subscribe", 1),
            (b"buy", 0),
            (b"sample", -1),
            (b"http://opds-spec.org/acquisition/sample", -1),
        ] {
            assert_eq!(acquisition_rank(r), n);
        }
        let mut s = Sniffer::default();
        assert_eq!(s.select(b"\xef\xbb"), None);
        assert_eq!(s.select(b"\xbf \n{"), Some((Format::Json, &b"{"[..])));
        assert_eq!(s.select(b" "), Some((Format::Json, &b" "[..])));
    }
}
