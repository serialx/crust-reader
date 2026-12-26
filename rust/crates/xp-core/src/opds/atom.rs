#![forbid(unsafe_code)]
//! OPDS 1.x. The SDK accepts a prefixed tag by substring, but uses exact
//! attribute names except for the two namespace-independent facet fields.
use super::{
    stream::{attr, Stream},
    *,
};
use crate::xml::{Event, Kind as Xml};

fn tag(name: &[u8], suffix: &[u8]) -> bool {
    name == suffix
        || name
            .iter()
            .enumerate()
            .any(|(i, &c)| c == b':' && name[i + 1..].starts_with(suffix))
}

fn append(out: &mut Vec<u8>, value: &[u8], cap: usize) -> Result<(), Error> {
    let len = value.len().min(cap.saturating_sub(out.len()));
    out.try_reserve(len)?;
    out.extend_from_slice(&value[..len]);
    Ok(())
}

#[derive(Clone, Copy)]
enum PageField {
    Total,
    PerPage,
    Start,
}

#[derive(Default)]
struct Paging {
    target: Option<PageField>,
    total: i32,
    per_page: i32,
    start: i32,
}

impl Paging {
    fn complete(&mut self, field: PageField, bytes: &[u8], feed: &mut Feed) {
        // strtol reads a signed decimal prefix and ignores the remaining text.
        let mut digits = bytes
            .iter()
            .copied()
            .skip_while(|c| matches!(c, b' ' | 9..=13))
            .peekable();
        let negative = digits.peek() == Some(&b'-');
        if matches!(digits.peek(), Some(b'-' | b'+')) {
            digits.next();
        }
        // A malformed feed can nest paging inside a title and reuse the
        // longer title buffer. Accumulate with the target's strtol limits,
        // including the extra negative value at LONG_MIN.
        let value = digits.take_while(u8::is_ascii_digit).fold(0isize, |n, d| {
            let digit = isize::from(d - b'0');
            n.saturating_mul(10)
                .saturating_add(if negative { -digit } else { digit })
        }) as i32;
        match field {
            PageField::Total => self.total = value,
            PageField::PerPage => self.per_page = value,
            PageField::Start => self.start = value,
        }
        feed.current_page = if self.per_page > 0 && self.start > 0 {
            (self.start - 1) / self.per_page + 1
        } else {
            0
        };
        feed.page_count = if self.total > 0 && self.per_page > 0 {
            self.total.wrapping_add(self.per_page).wrapping_sub(1) / self.per_page
        } else {
            0
        };
    }
}

#[derive(Clone, Copy)]
enum Description {
    Summary,
    Content,
}

#[derive(Default)]
struct Book {
    collect: bool,
    titled: bool,
    linked: bool,
    rank: i8,
    plain: bool,
    author: bool,
    author_name: bool,
    id: bool,
    description: Option<Description>,
    markup: bool,
    link: bool,
    chosen_purchase: bool,
    price: bool,
}

pub struct Atom {
    xml: Stream,
    state: State,
}

struct State {
    feed: Feed,
    blocks: fn() -> Blocks,
    text: Vec<u8>,
    group: Vec<u8>,
    currency: Vec<u8>,
    draft: Draft,
    book: Option<Book>,
    title_depth: usize,
    feed_title: bool,
    paging: Paging,
}

impl Atom {
    pub(super) fn take_feed(&mut self) -> Feed {
        core::mem::take(&mut self.state.feed)
    }
    pub fn new(blocks: fn() -> Blocks) -> Result<Self, Error> {
        Ok(Self::with_feed(Feed::new(blocks())?, blocks))
    }
    /// Infallible, so a caller can construct it straight into its slot.
    pub(super) fn with_feed(feed: Feed, blocks: fn() -> Blocks) -> Self {
        Self {
            xml: Stream::default(),
            state: State {
                feed,
                blocks,
                text: Vec::new(),
                group: Vec::new(),
                currency: Vec::new(),
                draft: Draft::default(),
                book: None,
                title_depth: 0,
                feed_title: false,
                paging: Paging::default(),
            },
        }
    }
    fn parse(&mut self, input: &[u8], last: bool) -> Result<(), Error> {
        self.xml.run(input, last, |event, value| match event.kind {
            Xml::Start => self.state.start(value, event),
            Xml::End => self.state.end(value),
            Xml::Text => self.state.characters(value),
            _ => Ok(()),
        })
    }
}

impl Consumer for Atom {
    fn write(&mut self, input: &[u8]) -> Result<(), Error> {
        self.parse(input, false)
    }
    fn finish(&mut self) -> Result<(), Error> {
        self.parse(&[], true)
    }
    fn feed(&self) -> &Feed {
        &self.state.feed
    }
    fn into_feed(self) -> Feed {
        self.state.feed
    }
}

impl State {
    fn start(&mut self, name: &[u8], e: &Event<'_>) -> Result<(), Error> {
        if self.title_depth != 0 {
            self.title_depth += 1;
            return Ok(());
        }
        if tag(name, b"entry") {
            self.book = Some(Book {
                collect: self.feed.entries.len() < self.feed.entry_limit,
                rank: -1,
                ..Book::default()
            });
            self.text.clear();
            let d = &mut self.draft;
            d.title.clear();
            d.author.clear();
            d.id.clear();
            d.description.clear();
            d.cover_href.clear();
            d.href.clear();
            d.detail.clear();
            d.kind = Kind::Navigation;
            d.lcp_license = false;
            d.purchase = false;
            return Ok(());
        }
        if self.book.as_ref().is_some_and(|b| b.description.is_some()) {
            return self.space();
        }
        if tag(name, b"link") {
            if let Some(href) = attr(e, b"href", false) {
                let rel = attr(e, b"rel", false).unwrap_or_default();
                if rel == b"search" {
                    let dst = if contains(href, b"{searchTerms}") {
                        &mut self.feed.search_template
                    } else {
                        &mut self.feed.search_description
                    };
                    assign(dst, href, MAX_HREF)?;
                }
                if let Some(book) = &mut self.book {
                    book.link(
                        &mut self.draft,
                        rel,
                        href,
                        attr(e, b"type", false).unwrap_or_default(),
                    )?;
                } else {
                    self.feed_link(e, rel, href)?;
                }
            }
        }
        let Some(book) = &mut self.book else {
            if tag(name, b"title") {
                self.feed_title = true;
            } else if tag(name, b"totalResults") {
                self.paging.target = Some(PageField::Total);
            } else if tag(name, b"itemsPerPage") {
                self.paging.target = Some(PageField::PerPage);
            } else if tag(name, b"startIndex") {
                self.paging.target = Some(PageField::Start);
            } else {
                return Ok(());
            }
            self.text.clear();
            return Ok(());
        };
        if book.link && book.collect && tag(name, b"price") {
            book.price = true;
            let currency = attr(e, b"currencycode", false)
                .or_else(|| attr(e, b"currency", false))
                .unwrap_or_default();
            assign(&mut self.currency, currency, 8)?;
        } else if tag(name, b"title") {
            self.title_depth = 1;
            book.titled = false;
        } else if tag(name, b"summary") || tag(name, b"content") {
            book.description = Some(if tag(name, b"content") {
                Description::Content
            } else {
                Description::Summary
            });
            book.markup = false;
        } else if !book.collect {
            return Ok(());
        } else if tag(name, b"author") {
            book.author = true;
            return Ok(());
        } else if book.author && tag(name, b"name") {
            book.author_name = true;
        } else if tag(name, b"id") {
            book.id = true;
        } else {
            return Ok(());
        }
        self.text.clear();
        Ok(())
    }

    fn feed_link(&mut self, e: &Event<'_>, rel: &[u8], href: &[u8]) -> Result<(), Error> {
        let target = match rel {
            b"next" => &mut self.feed.next,
            b"previous" | b"prev" => &mut self.feed.previous,
            b"first" => &mut self.feed.first,
            b"last" => &mut self.feed.last,
            _ if contains(rel, b"opds-spec.org/shelf") => &mut self.feed.shelf,
            _ if contains(rel, b"opds-spec.org/wishlist") => &mut self.feed.wishlist,
            _ if contains(rel, b"opds-spec.org/history") => &mut self.feed.history,
            _ if contains(rel, b"opds-spec.org/facet") => return self.facet(e, href),
            _ => return Ok(()),
        };
        assign(target, href, MAX_HREF)
    }

    fn facet(&mut self, e: &Event<'_>, href: &[u8]) -> Result<(), Error> {
        let Some(title) = attr(e, b"title", false).filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        if !self.feed.facet_room_with(self.blocks)? {
            return Ok(());
        }
        let arena = &mut self.feed.arena;
        let mut row = Entry {
            title: arena.store(&title[..title.len().min(MAX_TITLE)])?,
            href: arena.store(&href[..href.len().min(MAX_HREF)])?,
            ..Entry::default()
        };
        if let Some(count) = attr(e, b"count", true) {
            row.detail = arena.store(&count[..count.len().min(12)])?;
        }
        if let Some(group) = attr(e, b"facetGroup", true).filter(|s| *s != self.group) {
            row.heading = arena.store(&group[..group.len().min(MAX_TITLE)])?;
            // Compare the full group even when its visible label is clipped.
            assign(&mut self.group, group, group.len())?;
        }
        self.feed.facets.push(row);
        Ok(())
    }

    fn end(&mut self, name: &[u8]) -> Result<(), Error> {
        if self.title_depth != 0 {
            self.title_depth -= 1;
            if self.title_depth == 0 && self.book.as_ref().is_some_and(|b| b.collect) {
                assign(&mut self.draft.title, &self.text, MAX_TITLE)?;
            }
            return Ok(());
        }
        if tag(name, b"entry") {
            if self.book.take().is_some_and(|b| b.titled && b.linked) {
                self.feed.push(&self.draft)?;
            }
            return Ok(());
        }
        let Some(book) = &mut self.book else {
            if self.feed_title && tag(name, b"title") {
                assign(&mut self.feed.title, &self.text, MAX_TITLE)?;
                self.feed_title = false;
            } else if let Some(field) = self.paging.target.take() {
                self.paging.complete(field, &self.text, &mut self.feed);
            }
            return Ok(());
        };
        if let Some(source) = book.description {
            if tag(name, b"summary") || tag(name, b"content") {
                if book.collect
                    && (matches!(source, Description::Content) || self.draft.description.is_empty())
                {
                    while self.text.last() == Some(&b' ') {
                        self.text.pop();
                    }
                    assign(&mut self.draft.description, &self.text, MAX_DESCRIPTION)?;
                }
                book.description = None;
            }
        } else if book.price && tag(name, b"price") {
            if book.chosen_purchase && !self.text.is_empty() {
                let out = &mut self.draft.detail;
                assign(out, &self.text, 16)?;
                if !self.currency.is_empty() {
                    append(out, b" ", 17)?;
                    append(out, &self.currency, 25)?;
                }
            }
            book.price = false;
        } else if tag(name, b"link") {
            book.link = false;
            book.chosen_purchase = false;
        } else if tag(name, b"author") {
            book.author = false;
        } else if book.author_name && tag(name, b"name") {
            assign(&mut self.draft.author, &self.text, MAX_AUTHOR)?;
            book.author_name = false;
        } else if book.id && tag(name, b"id") {
            assign(&mut self.draft.id, &self.text, MAX_ID)?;
            book.id = false;
        }
        Ok(())
    }

    fn space(&mut self) -> Result<(), Error> {
        if !self.text.is_empty() && self.text.last() != Some(&b' ') {
            append(&mut self.text, b" ", MAX_DESCRIPTION)?;
        }
        Ok(())
    }

    fn characters(&mut self, value: &[u8]) -> Result<(), Error> {
        let Some(book) = &mut self.book else {
            if self.feed_title {
                return append(&mut self.text, value, MAX_TITLE);
            }
            if self.paging.target.is_some() {
                return append(&mut self.text, value, 16);
            }
            return Ok(());
        };
        if self.title_depth != 0 {
            book.titled |= !value.is_empty();
            if book.collect {
                append(&mut self.text, value, MAX_TITLE)?;
            }
            return Ok(());
        }
        if !book.collect {
            return Ok(());
        }
        if book.description.is_some() {
            for &c in value {
                if self.text.len() >= MAX_DESCRIPTION {
                    break;
                }
                if c == b'<' {
                    book.markup = true;
                } else if book.markup {
                    book.markup = c != b'>';
                    continue;
                }
                let out = if matches!(c, b'<' | b'\r' | b'\n' | b'\t') {
                    b' '
                } else {
                    c
                };
                if out == b' ' && (self.text.is_empty() || self.text.last() == Some(&b' ')) {
                    continue;
                }
                append(&mut self.text, &[out], MAX_DESCRIPTION)?;
            }
        } else if book.price {
            append(&mut self.text, value, 16)?;
        } else if book.author_name {
            append(&mut self.text, value, MAX_AUTHOR)?;
        } else if book.id {
            append(&mut self.text, value, MAX_ID)?;
        }
        Ok(())
    }
}

impl Book {
    fn link(&mut self, row: &mut Draft, rel: &[u8], href: &[u8], mime: &[u8]) -> Result<(), Error> {
        self.link = true;
        self.chosen_purchase = false;
        let rank = acquisition_rank(rel);
        let epub = mime == b"application/epub+zip";
        let lcp = mime == b"application/vnd.readium.lcp.license.v1.0+json";
        if rank >= 0 && (epub || lcp) {
            let plain = epub && (contains(href, b".epub") || contains(href, b"/epub/"));
            let better = rank > self.rank
                || (rank == self.rank && ((epub && row.lcp_license) || (plain && !self.plain)));
            if !better {
                return Ok(());
            }
            self.rank = rank;
            self.plain = plain;
            row.kind = Kind::Book;
            row.lcp_license = lcp;
            row.purchase = rank == 0;
            row.detail.clear();
            self.chosen_purchase = row.purchase;
        } else if contains(mime, b"application/atom+xml") && rel != b"search" {
            if row.kind == Kind::Book {
                return Ok(());
            }
        } else {
            if self.collect
                && contains(rel, b"opds-spec.org/image")
                && (!contains(rel, b"/thumbnail") || row.cover_href.is_empty())
            {
                assign(&mut row.cover_href, href, MAX_HREF)?;
            }
            return Ok(());
        }
        self.linked = !href.is_empty();
        if self.collect {
            assign(&mut row.href, href, MAX_HREF)?;
        }
        Ok(())
    }
}
