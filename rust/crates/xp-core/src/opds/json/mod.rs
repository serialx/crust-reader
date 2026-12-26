#![forbid(unsafe_code)]
//! OPDS 2 feeds and standalone publication responses. Feed and detail
//! documents share the metadata grammar but select acquisitions differently.
use super::{
    acquisition_rank, assign, contains, Blocks, Consumer, Draft, Entry, Error, Feed, Kind, Vec,
    MAX_AUTHOR, MAX_DESCRIPTION, MAX_HREF, MAX_ID, MAX_TITLE, SEE_ALL_ID,
};
use crate::json::{number, reader::Kind as Token};
use sax::{Events, Sax};

mod links;
mod resolve;
pub(crate) mod sax;
use links::Link;
pub use resolve::Resolver;

#[derive(Default)]
pub struct Publication {
    pub entry: Draft,
    pub language: Vec<u8>,
    pub publisher: Vec<u8>,
    pub published: Vec<u8>,
    pub availability: Availability,
}

pub struct Availability {
    pub state: Vec<u8>,
    pub copies_total: i32,
    pub copies_available: i32,
    pub holds_total: i32,
    pub holds_position: i32,
}

impl Default for Availability {
    fn default() -> Self {
        Self {
            state: Vec::new(),
            copies_total: -1,
            copies_available: -1,
            holds_total: -1,
            holds_position: -1,
        }
    }
}

impl Availability {
    pub fn present(&self) -> bool {
        !self.state.is_empty()
            || [
                self.copies_total,
                self.copies_available,
                self.holds_total,
                self.holds_position,
            ]
            .iter()
            .any(|&v| v >= 0)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    FeedRoot,
    FeedMeta,
    FeedTitle,
    FeedLinks,
    FeedLink,
    Groups,
    Group,
    GroupMeta,
    GroupLinks,
    GroupLink,
    Navigation,
    NavLink,
    Facets,
    Facet,
    FacetMeta,
    FacetLinks,
    FacetLink,
    FacetProps,
    Books,
    Book,
    Meta,
    Title,
    Authors,
    Author,
    Images,
    Image,
    Links,
    BookLink,
    Rel,
    Properties,
    Price,
    Available,
    Holds,
    Copies,
    #[default]
    Skip,
}

impl Scope {
    fn child(self, key: &[u8], object: bool, detail: bool) -> Self {
        use Scope::*;
        match (self, key, object) {
            (FeedRoot, b"metadata", true) => FeedMeta,
            (FeedRoot, b"links", false) => FeedLinks,
            (FeedRoot, b"groups", false) => Groups,
            (FeedRoot, b"facets", false) => Facets,
            (FeedRoot | Group, b"navigation", false) => Navigation,
            (FeedRoot | Group, b"publications", false) => Books,
            (FeedMeta, b"title", true) => FeedTitle,
            (FeedLinks, _, true) => FeedLink,
            (Groups, _, true) => Group,
            (Group, b"metadata", true) => GroupMeta,
            (Group, b"links", false) => GroupLinks,
            (GroupLinks, _, true) => GroupLink,
            (Navigation, _, true) => NavLink,
            (Facets, _, true) => Facet,
            (Facet, b"metadata", true) => FacetMeta,
            (Facet, b"links", false) => FacetLinks,
            (FacetLinks, _, true) => FacetLink,
            (FacetLink, b"properties", true) => FacetProps,
            (Books, _, true) => Book,
            (Book, b"metadata", true) => Meta,
            (Book, b"images", false) => Images,
            (Book, b"links", false) => Links,
            (Meta, b"title", true) => Title,
            (Meta, b"author", false) => Authors,
            (Meta, b"author", true) | (Authors, _, true) => Author,
            (Images, _, true) => Image,
            (Links, _, true) => BookLink,
            (FeedLink | GroupLink | FacetLink | BookLink, b"rel", false) => Rel,
            (BookLink, b"properties", true) => Properties,
            (Properties, b"price", true) => Price,
            (Properties, b"availability", true) if detail => Available,
            (Properties, b"holds", true) if detail => Holds,
            (Properties, b"copies", true) if detail => Copies,
            _ => Skip,
        }
    }
}

#[derive(Default)]
struct Catalog {
    detail: bool,
    stack: [Scope; sax::DEPTH],
    depth: usize,
    saw_root: bool,
    key: [u8; 24],
    language: [u8; 12],
    locked: bool,
    feed: Feed,
    total: i32,
    per_page: i32,
    publication: Publication,
    link: Link,
    rank: i8,
    plain: bool,
    group_title: Vec<u8>,
    group_href: Vec<u8>,
    group_start: usize,
    previews: usize,
    saw_groups: bool,
    saw_top: bool,
    top: u64,
    facet_title: Vec<u8>,
    facet_start: usize,
    facet_blocks: Option<fn() -> Blocks>,
}

pub struct FeedParser {
    sax: Sax,
    state: Catalog,
}

impl FeedParser {
    pub(super) fn take_feed(&mut self) -> Feed {
        core::mem::take(&mut self.state.feed)
    }
    pub fn new(
        blocks: Blocks,
        facet_blocks: fn() -> Blocks,
        language: &[u8],
    ) -> Result<Self, Error> {
        Ok(Self::with_feed(Feed::new(blocks)?, facet_blocks, language))
    }
    /// Infallible, so a caller can construct it straight into its slot.
    pub(in crate::opds) fn with_feed(
        feed: Feed,
        facet_blocks: fn() -> Blocks,
        language: &[u8],
    ) -> Self {
        let mut state = Catalog {
            feed,
            facet_blocks: Some(facet_blocks),
            ..Catalog::default()
        };
        set(&mut state.language, language);
        Self {
            sax: Sax::default(),
            state,
        }
    }
}

impl Consumer for FeedParser {
    fn write(&mut self, input: &[u8]) -> Result<(), Error> {
        self.sax.write(input, &mut self.state)
    }
    fn finish(&mut self) -> Result<(), Error> {
        if !self.state.saw_root {
            return Err(Error::Invalid);
        }
        if self.state.depth == 0 && self.state.saw_groups {
            self.state.reorder();
        }
        self.sax.finish()
    }
    fn feed(&self) -> &Feed {
        &self.state.feed
    }
    fn into_feed(self) -> Feed {
        self.state.feed
    }
}

pub struct PublicationParser {
    sax: Sax,
    state: Catalog,
}

impl PublicationParser {
    pub fn new(language: &[u8]) -> Self {
        let mut state = Catalog {
            detail: true,
            ..Catalog::default()
        };
        set(&mut state.language, language);
        Self {
            sax: Sax::default(),
            state,
        }
    }
    pub fn write(&mut self, input: &[u8]) -> Result<(), Error> {
        self.sax.write(input, &mut self.state)
    }
    pub fn finish(&self) -> Result<(), Error> {
        self.sax.finish()?;
        if self.state.publication.entry.title.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub fn into_publication(self) -> Publication {
        self.state.publication
    }
}

fn set(buf: &mut [u8], value: &[u8]) {
    let n = value.len().min(buf.len() - 1);
    buf[..n].copy_from_slice(&value[..n]);
    buf[n] = 0;
}

// Keys, relation names and media types use C string comparison. Stored text
// keeps its explicit length even when a JSON escape decodes to zero.
fn cstr(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap_or_default()
}

fn integer(bytes: &[u8]) -> i32 {
    // strtol stops at the decimal point or exponent, saturating at LONG_MAX/MIN.
    let negative = bytes.starts_with(b"-");
    let mut value: core::ffi::c_long = 0;
    for &b in &bytes[negative as usize..] {
        if !b.is_ascii_digit() {
            break;
        }
        let digit = (b - b'0') as core::ffi::c_long;
        value = value
            .saturating_mul(10)
            .saturating_add(if negative { -digit } else { digit });
    }
    value as i32
}

impl Catalog {
    fn current(&self) -> Scope {
        if self.depth != 0 {
            self.stack[self.depth - 1]
        } else if self.detail {
            Scope::Book
        } else {
            Scope::FeedRoot
        }
    }

    fn string(&mut self, value: &[u8]) -> Result<(), Error> {
        use Scope::*;
        let scope = self.current();
        let key = cstr(&self.key);
        let doc = &mut self.publication;
        let row = &mut doc.entry;
        match (scope, key) {
            (FeedLink | GroupLink | NavLink | FacetLink | BookLink, _) => {
                self.link.string(key, value, self.detail)?
            }
            (Rel, _) => self.link.relation(cstr(value)),
            (FeedMeta, b"title") => assign(&mut self.feed.title, value, MAX_TITLE)?,
            (GroupMeta, b"title") => assign(&mut self.group_title, value, MAX_TITLE)?,
            (FacetMeta, b"title") => assign(&mut self.facet_title, value, MAX_TITLE)?,
            (FeedTitle | Title, _) => {
                let title = if scope == FeedTitle {
                    &mut self.feed.title
                } else {
                    &mut row.title
                };
                let lang = cstr(&self.language);
                let preferred = !lang.is_empty()
                    && key.len() >= lang.len()
                    && key[..lang.len()].eq_ignore_ascii_case(lang)
                    && matches!(key.get(lang.len()), None | Some(b'-'));
                if preferred || (!self.locked && title.is_empty()) {
                    assign(title, value, MAX_TITLE)?;
                    self.locked = preferred;
                }
            }
            (Meta, b"title") => assign(&mut row.title, value, MAX_TITLE)?,
            (Meta, b"author") | (Author, b"name") | (Authors, _) if row.author.is_empty() => {
                assign(&mut row.author, value, MAX_AUTHOR)?
            }
            (Meta, b"identifier") if !self.detail => assign(&mut row.id, value, MAX_ID)?,
            (Meta, b"description") => assign(
                &mut row.description,
                value,
                if self.detail { 2048 } else { MAX_DESCRIPTION },
            )?,
            (Meta, b"language") if self.detail => assign(&mut doc.language, value, 32)?,
            (Meta, b"publisher") if self.detail => assign(&mut doc.publisher, value, 120)?,
            (Meta, b"published" | b"modified") if self.detail && doc.published.is_empty() => {
                assign(&mut doc.published, value, 40)?
            }
            (Image, b"href") if row.cover_href.is_empty() => {
                assign(&mut row.cover_href, value, MAX_HREF)?
            }
            (Available, b"state") => assign(&mut self.link.availability.state, value, 24)?,
            (Price, b"currency") => assign(&mut self.link.currency, value, 8)?,
            _ => {}
        }
        Ok(())
    }

    fn number(&mut self, bytes: &[u8]) -> Result<(), Error> {
        use Scope::*;
        let n = integer(bytes);
        match (self.current(), cstr(&self.key)) {
            (FeedMeta, b"numberOfItems") => self.total = n,
            (FeedMeta, b"itemsPerPage") => self.per_page = n,
            (FeedMeta, b"currentPage") => self.feed.current_page = n.max(0),
            (FacetProps, b"numberOfItems") => self.link.count = n,
            (Price, b"value") => assign(&mut self.link.price, bytes, 16)?,
            (Holds, b"total") => self.link.availability.holds_total = n,
            (Holds, b"position") => self.link.availability.holds_position = n,
            (Copies, b"total") => self.link.availability.copies_total = n,
            (Copies, b"available") => self.link.availability.copies_available = n,
            _ => {}
        }
        self.feed.page_count = if self.total > 0 && self.per_page > 0 {
            self.total.wrapping_add(self.per_page - 1) / self.per_page
        } else {
            0
        };
        Ok(())
    }
}

impl Events for Catalog {
    fn token(&mut self, kind: Token, bytes: &[u8]) -> Result<(), Error> {
        match kind {
            Token::Key => set(&mut self.key, bytes),
            Token::String => self.string(bytes)?,
            Token::Number => self.number(bytes)?,
            Token::Bool(value)
                if matches!(self.current(), Scope::FeedLink | Scope::BookLink)
                    && cstr(&self.key) == b"templated" =>
            {
                self.link.templated = value
            }
            _ => {}
        }
        Ok(())
    }

    fn open(&mut self, object: bool) {
        use Scope::*;
        let scope = if self.saw_root {
            self.current().child(cstr(&self.key), object, self.detail)
        } else {
            self.saw_root = object || !self.detail;
            if !object {
                Skip
            } else if self.detail {
                Book
            } else {
                FeedRoot
            }
        };
        match scope {
            FeedLink | GroupLink | NavLink | FacetLink | BookLink => self.link.reset(),
            Book => {
                self.rank = -1;
                self.plain = false;
                let row = &mut self.publication.entry;
                row.kind = Kind::Book;
                if !self.detail {
                    row.purchase = false;
                    row.indirect = false;
                    row.lcp_license = false;
                    row.href.clear();
                    row.title.clear();
                    row.author.clear();
                    row.id.clear();
                    row.detail.clear();
                    row.self_href.clear();
                    row.description.clear();
                    row.cover_href.clear();
                }
            }
            FeedTitle | Title => self.locked = false,
            Group => {
                self.saw_groups = true;
                self.feed.total_unknown = self.saw_top;
                self.group_start = self.feed.entries.len();
                self.group_title.clear();
                self.group_href.clear();
                self.previews = 0;
            }
            Facet => {
                self.facet_start = self.feed.facets.len();
                self.facet_title.clear();
            }
            _ => {}
        }
        self.stack[self.depth] = scope;
        self.depth += 1;
        if object || !self.detail {
            self.key[0] = 0;
        }
    }

    fn close(&mut self, object: bool) -> Result<(), Error> {
        use Scope::*;
        if self.depth == 0 {
            return Ok(());
        }
        let scope = self.current();
        self.depth -= 1;
        self.key[0] = 0;
        if self.detail && !object {
            return Ok(());
        }
        let parent = self.depth.checked_sub(2).map(|i| self.stack[i]);
        match scope {
            FeedLink => self.link.feed(&mut self.feed)?,
            GroupLink if self.link.rels.self_link && self.group_href.is_empty() => {
                core::mem::swap(&mut self.group_href, &mut self.link.href)
            }
            NavLink => self.navigation(parent == Some(FeedRoot))?,
            FacetLink => self.facet()?,
            BookLink => self.acquire()?,
            Book if !self.detail => {
                let row = &self.publication.entry;
                if row.title.is_empty() || (row.href.is_empty() && row.self_href.is_empty()) {
                    return Ok(());
                }
                if parent == Some(Group) {
                    if self.previews >= 5 {
                        return Ok(());
                    }
                    self.previews += 1;
                }
                self.feed.push(row)?;
            }
            Group => self.end_group()?,
            Facet if !self.facet_title.is_empty() => {
                if let Some(first) = self.feed.facets.get_mut(self.facet_start) {
                    first.heading = self.feed.arena.store(&self.facet_title)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

/// Pages only grow during parsing, so the final allocation is also the peak.
pub fn arena_usage(feed: &Feed) -> (usize, usize) {
    let pages = &feed.arena.pages;
    let reserved = pages.capacity() * core::mem::size_of::<Vec<u8>>()
        + pages.iter().map(Vec::capacity).sum::<usize>();
    (reserved, pages.iter().map(Vec::len).sum())
}
