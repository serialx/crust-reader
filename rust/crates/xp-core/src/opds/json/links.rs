#![forbid(unsafe_code)]
use super::*;
const _: () = assert!(super::super::MAX_ENTRIES <= u64::BITS as usize);

pub(super) const EPUB: &[u8] = b"application/epub+zip";

#[derive(Default)]
pub(super) struct Relations {
    pub self_link: bool,
    search: bool,
    next: bool,
    previous: bool,
    first: bool,
    last: bool,
    shelf: bool,
    wishlist: bool,
    history: bool,
}

#[derive(Default)]
pub(super) struct Link {
    pub rels: Relations,
    pub templated: bool,
    pub count: i32,
    pub price: Vec<u8>,
    pub currency: Vec<u8>,
    pub href: Vec<u8>,
    pub availability: Availability,
    title: Vec<u8>,
    rank: i8,
    epub: bool,
    doc: bool,
    lcp: bool,
}

impl Link {
    pub fn reset(&mut self) {
        self.rels = Relations::default();
        self.rank = -1;
        self.epub = false;
        self.doc = false;
        self.lcp = false;
        self.templated = false;
        self.count = -1;
        self.href.clear();
        self.title.clear();
        self.price.clear();
        self.currency.clear();
        self.availability.state.clear();
        self.availability = Availability {
            state: core::mem::take(&mut self.availability.state),
            ..Availability::default()
        };
    }

    pub fn relation(&mut self, rel: &[u8]) {
        self.rank = self.rank.max(acquisition_rank(rel));
        let r = &mut self.rels;
        match rel {
            b"self" => r.self_link = true,
            b"search" => r.search = true,
            b"next" => r.next = true,
            b"prev" | b"previous" => r.previous = true,
            b"first" => r.first = true,
            b"last" => r.last = true,
            _ => {
                r.shelf |= contains(rel, b"opds-spec.org/shelf");
                r.history |= contains(rel, b"opds-spec.org/history");
                r.wishlist |= contains(rel, b"opds-spec.org/wishlist");
            }
        }
    }

    pub fn string(&mut self, key: &[u8], value: &[u8], detail: bool) -> Result<(), Error> {
        match key {
            b"href" => assign(&mut self.href, value, MAX_HREF)?,
            b"title" if !detail => assign(&mut self.title, value, MAX_TITLE)?,
            b"rel" => self.relation(cstr(value)),
            b"type" => match cstr(value) {
                EPUB => self.epub = true,
                b"application/opds-publication+json" => self.doc = true,
                b"application/vnd.readium.lcp.license.v1.0+json" if !detail => self.lcp = true,
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }

    pub fn feed(&self, out: &mut Feed) -> Result<(), Error> {
        if self.href.is_empty() {
            return Ok(());
        }
        let r = &self.rels;
        if r.search && (self.templated || self.href.contains(&b'{')) {
            if out.search_template.is_empty() {
                assign(&mut out.search_template, &self.href, MAX_HREF)?;
            }
            return Ok(());
        }
        for (matched, field) in [
            (r.next, &mut out.next),
            (r.previous, &mut out.previous),
            (r.first, &mut out.first),
            (r.last, &mut out.last),
            (r.shelf, &mut out.shelf),
            (r.history, &mut out.history),
            (r.wishlist, &mut out.wishlist),
        ] {
            if matched && field.is_empty() {
                assign(field, &self.href, MAX_HREF)?;
            }
        }
        Ok(())
    }

    fn purchase(&self, row: &mut Draft) -> Result<(), Error> {
        row.purchase = true;
        if row.detail.is_empty() && !self.price.is_empty() {
            row.detail
                .try_reserve(self.price.len() + 1 + self.currency.len())?;
            row.detail.extend_from_slice(&self.price);
            if !self.currency.is_empty() {
                row.detail.push(b' ');
                row.detail.extend_from_slice(&self.currency);
            }
        }
        Ok(())
    }
}

impl Catalog {
    pub(super) fn acquire(&mut self) -> Result<(), Error> {
        let l = &mut self.link;
        let row = &mut self.publication.entry;
        if l.href.is_empty() {
            return Ok(());
        }
        if !self.detail && l.rels.self_link && l.doc && row.self_href.is_empty() {
            core::mem::swap(&mut row.self_href, &mut l.href);
            return Ok(());
        }
        if l.rank < 0 {
            return Ok(());
        }
        if !(l.epub || l.doc || l.lcp) {
            if l.rank == 0 && !row.purchase {
                l.purchase(row)?;
            }
            return Ok(());
        }
        let plain = l.epub && (contains(&l.href, b".epub") || contains(&l.href, b"/epub/"));
        // Only feed rows break ties. A detail document keeps the first link
        // at the best rank, including its availability and price.
        let tie = !self.detail
            && l.rank == self.rank
            && ((l.epub && (row.indirect || row.lcp_license || (plain && !self.plain)))
                || (l.lcp && row.indirect && !row.lcp_license));
        if !row.href.is_empty() && l.rank <= self.rank && !tie {
            return Ok(());
        }
        self.rank = l.rank;
        self.plain = plain;
        core::mem::swap(&mut row.href, &mut l.href);
        core::mem::swap(&mut self.publication.availability, &mut l.availability);
        row.lcp_license = l.lcp;
        row.indirect = !l.epub && !l.lcp;
        row.purchase = false;
        row.detail.clear();
        if l.rank == 0 {
            l.purchase(row)?;
        }
        Ok(())
    }

    fn covered(&self, title: &[u8], href: &[u8]) -> bool {
        let a = &self.feed.arena;
        self.feed.entries.iter().any(|e| {
            (!e.heading.is_empty() && a.get(e.heading) == title)
                || (a.get(e.id) == SEE_ALL_ID && a.get(e.href) == href)
        })
    }

    pub(super) fn navigation(&mut self, top: bool) -> Result<(), Error> {
        let link = &self.link;
        if link.href.is_empty() || link.title.is_empty() {
            return Ok(());
        }
        self.saw_top |= top;
        self.feed.total_unknown = self.saw_top && self.saw_groups;
        let n = self.feed.entries.len();
        if n >= self.feed.entry_limit {
            if !(top && self.saw_groups && self.covered(&link.title, &link.href)) {
                self.feed.omitted += 1;
            }
            return Ok(());
        }
        if top {
            self.top |= 1 << n;
        }
        self.feed.entries.push(Entry {
            title: self.feed.arena.store(&link.title)?,
            href: self.feed.arena.store(&link.href)?,
            ..Entry::default()
        });
        Ok(())
    }

    pub(super) fn end_group(&mut self) -> Result<(), Error> {
        let f = &mut self.feed;
        if !self.group_href.is_empty() {
            if f.entries.len() >= f.entry_limit {
                f.omitted += 1;
            } else {
                f.entries.push(Entry {
                    id: f.arena.store(SEE_ALL_ID)?,
                    href: f.arena.store(&self.group_href)?,
                    ..Entry::default()
                });
            }
        }
        if let Some(first) = f.entries.get_mut(self.group_start) {
            first.heading = f.arena.store(&self.group_title)?;
        }
        Ok(())
    }

    // Original positions fit in 62 bits. Only top-level navigation moves,
    // so headings and see-all rows remain available during the entire pass.
    pub(super) fn reorder(&mut self) {
        let mut removed = 0;
        while self.top != 0 {
            let index = self.top.trailing_zeros() as usize - removed;
            self.top &= self.top - 1;
            let row = self.feed.entries.remove(index);
            removed += 1;
            let a = &self.feed.arena;
            if !self.covered(a.get(row.title), a.get(row.href)) {
                self.feed.entries.push(row);
            }
        }
    }

    pub(super) fn facet(&mut self) -> Result<(), Error> {
        let link = &self.link;
        if link.href.is_empty() || link.title.is_empty() {
            return Ok(());
        }
        let f = &mut self.feed;
        let blocks = if f.facets.capacity() == 0 {
            self.facet_blocks.ok_or(Error::Invalid)?()
        } else {
            Blocks::HOST
        };
        if !f.facet_room(blocks)? {
            return Ok(());
        }
        let mut buf = [0; 32];
        let detail = if link.count >= 0 {
            number::integer(link.count as u64, &mut buf)
        } else {
            &[]
        };
        f.facets.push(Entry {
            title: f.arena.store(&link.title)?,
            href: f.arena.store(&link.href)?,
            detail: f.arena.store(detail)?,
            ..Entry::default()
        });
        Ok(())
    }
}
