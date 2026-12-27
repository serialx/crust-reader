#![forbid(unsafe_code)]
//! Publication metadata and acquisition target retained by the OPDS browser.
use super::*;
use crate::opds::{json::Publication, Arena, Error};

/// The retained entry: what the details page acquires (detailBook).
pub(super) struct Book {
    pub title: Text,
    pub author: Text,
    pub href: Text,
    pub self_href: Text,
    pub detail: Text,
    pub description: Text,
    pub cover_href: Text,
    pub purchase: bool,
    pub indirect: bool,
    pub lcp: bool,
}
impl Book {
    pub fn copy(arena: &Arena, entry: &Entry) -> Option<Self> {
        let t = |span| Text::copy(arena.get(span)).ok();
        Some(Self {
            title: t(entry.title)?,
            author: t(entry.author)?,
            href: t(entry.href)?,
            self_href: t(entry.self_href)?,
            detail: t(entry.detail)?,
            description: t(entry.description)?,
            cover_href: t(entry.cover_href)?,
            purchase: entry.purchase,
            indirect: entry.indirect,
            lcp: entry.lcp_license,
        })
    }
}

/// fillDetailInfo: the availability lines and the metadata line.
struct Info {
    status: &'static [u8],
    copies: Vec<u8>,
    holds: Vec<u8>,
}
fn info(publication: &Publication) -> Option<Info> {
    let av = &publication.availability;
    let mut out = Info {
        status: b"",
        copies: Vec::new(),
        holds: Vec::new(),
    };
    if !av.present() {
        return Some(out);
    }
    out.status = match &av.state[..] {
        b"available" => tr_bytes(STR_OPDS_AVAILABLE),
        b"ready" => tr_bytes(STR_OPDS_READY),
        b"reserved" => tr_bytes(STR_OPDS_RESERVED),
        b"unavailable" => tr_bytes(STR_OPDS_UNAVAILABLE),
        _ => b"",
    };
    if av.copies_total >= 0 {
        let available = av.copies_available.max(0);
        let values = [i64::from(available), i64::from(av.copies_total)];
        browse::format_numbers(tr_bytes(STR_OPDS_COPIES), &values, 64, &mut out.copies).ok()?;
    }
    if av.holds_position >= 0 {
        let values = [i64::from(av.holds_position)];
        browse::format_numbers(
            tr_bytes(STR_OPDS_HOLD_POSITION),
            &values,
            48,
            &mut out.holds,
        )
        .ok()?;
    } else if av.holds_total >= 0 {
        let values = [i64::from(av.holds_total)];
        browse::format_numbers(tr_bytes(STR_OPDS_HOLDS), &values, 48, &mut out.holds).ok()?;
    }
    Some(out)
}

impl Opds {
    /// openPublicationDetail.
    #[inline(never)]
    pub(super) fn open_details(&mut self, shell: &Shell<Self>, mut book: Book) {
        let Some(feed_url) = self.feed_url() else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let have_self = !book.self_href.is_empty();
        let target = if have_self {
            &book.self_href
        } else {
            &book.href
        };
        let Some(doc_url) = self.resolve(&feed_url, target.bytes()) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        // Let a remote fetch overlap the loading paint. A local opening can
        // otherwise publish Details before the renderer sees Loading.
        let copied = if have_self || !book.cover_href.is_empty() {
            shell.begin_loading()
        } else {
            shell.begin_details()
        };
        if !copied {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        self.release(shell);
        shell.release_font_caches();

        let publication = if have_self {
            match self.publication(&doc_url) {
                Ok(p) if !p.entry.title.is_empty() => Some(p),
                Err(Error::Allocation) => {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                }
                _ => None,
            }
        } else {
            None
        };
        let mut publication = match publication {
            Some(p) => p,
            None => match self.fallback(&book, &feed_url) {
                Some(p) => p,
                None => {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                }
            },
        };
        let entry = &mut publication.entry;
        let fill = |to: &mut Vec<u8>, from: &[u8]| -> Option<()> {
            to.try_reserve_exact(from.len()).ok()?;
            to.extend_from_slice(from);
            Some(())
        };
        if entry.description.is_empty()
            && fill(&mut entry.description, book.description.bytes()).is_none()
        {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        if entry.cover_href.is_empty() && !book.cover_href.is_empty() {
            match self.resolve(&feed_url, book.cover_href.bytes()) {
                Some(url) => entry.cover_href = url,
                None => {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                }
            }
        }
        if !entry.href.is_empty() {
            let Some(href) = self
                .resolve(&doc_url, &entry.href)
                .and_then(|h| Text::copy(&h).ok())
            else {
                shell.fail(STR_MEMORY_ERROR, b"");
                return;
            };
            book.href = href;
            book.indirect = entry.indirect;
            book.purchase = entry.purchase;
        }
        let cover_base = if have_self { &doc_url } else { &feed_url };
        if self
            .load_cover(cover_base, &publication.entry.cover_href)
            .is_none()
        {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }

        let Some(info) = info(&publication) else {
            self.remove_cover();
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let entry = &publication.entry;
        let metadata: &[u8] = if !entry.purchase && !entry.detail.is_empty() {
            &entry.detail
        } else {
            &publication.publisher
        };
        let av = &publication.availability;
        let action = tr_bytes(
            match browse::acquire_label(
                book.purchase,
                book.indirect,
                &av.state,
                av.copies_available,
                av.copies_total,
            ) {
                browse::Acquire::Buy => STR_OPDS_BUY,
                browse::Acquire::Download => STR_DOWNLOAD,
                browse::Acquire::PlaceHold => STR_OPDS_PLACE_HOLD,
                browse::Acquire::Borrow => STR_OPDS_BORROW,
            },
        );
        let header = shell.rows(|page, state| {
            let title = page.title(state);
            Text::copy(native::bytes(title)).ok()
        });
        let Some(header) = header else {
            self.remove_cover();
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let launch = crate::app::catalog::details::Spec {
            header: header.bytes(),
            title: &entry.title,
            author: &entry.author,
            source: b"",
            metadata,
            cover: self.cover.bytes(),
            status: info.status,
            copies: &info.copies,
            holds: &info.holds,
            heading: tr_bytes(STR_OPDS_ABOUT_BOOK),
            description: &entry.description,
            action,
            show_cover: true,
            html: true,
            temporary: true,
        };
        let pushed = app().is_some_and(|app| {
            crate::app::catalog::details::create(app, launch).is_some_and(|owner| shell.push(owner))
        });
        if !pushed {
            native::xp_opds_details_memory();
            self.remove_cover();
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        self.book = Some(book);
    }

    /// The list row when there is no self link or its document failed.
    fn fallback(&self, book: &Book, feed_url: &[u8]) -> Option<Publication> {
        let mut p = Publication::default();
        let e = &mut p.entry;
        let copy = |to: &mut Vec<u8>, from: &[u8]| -> Option<()> {
            to.try_reserve_exact(from.len()).ok()?;
            to.extend_from_slice(from);
            Some(())
        };
        copy(&mut e.title, book.title.bytes())?;
        copy(&mut e.author, book.author.bytes())?;
        if !book.href.is_empty() {
            e.href = self.resolve(feed_url, book.href.bytes())?;
        }
        e.indirect = book.indirect;
        e.purchase = book.purchase;
        if book.purchase {
            copy(&mut e.detail, book.detail.bytes())?;
        }
        Some(p)
    }

    /// fetchPublication. Only non-memory errors can use the list row.
    /// Out of line so the parser state is gone before the cover download.
    #[inline(never)]
    fn publication(&mut self, url: &[u8]) -> Result<Publication, Error> {
        self.client().publication(url)
    }

    #[inline(never)]
    fn load_cover(&mut self, base: &[u8], href: &[u8]) -> Option<()> {
        self.remove_cover();
        if href.is_empty() {
            return Some(());
        }
        let url = self.resolve(base, href)?;
        let png = url
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b".png") && w[0] == b'.');
        let tmp: &[u8] = if png {
            b"/.crosspoint/opds_cover.png"
        } else {
            b"/.crosspoint/opds_cover.jpg"
        };
        if free_heap() < 40_000 {
            native::xp_opds_cover_heap();
            return Some(());
        }
        let path = Text::copy(tmp).ok()?;
        let result = http_opds::download_cover(self.client(), &url, path.bytes());
        let code = match result {
            Ok(0) => {
                self.cover = path;
                return Some(());
            }
            Ok(code) => code as i32,
            Err(_) => 2,
        };
        native::xp_opds_cover_failed(code);
        storage::remove_cover(&path);
        (!matches!(result, Err(Error::Allocation))).then_some(())
    }

    /// The details page returned.
    #[inline(never)]
    pub(super) fn details_returned(&mut self, shell: &Shell<Self>, result: ActivityResult) {
        let cancelled = crate::app::catalog::details::cancelled(result);
        let Some(book) = self.book.take() else {
            return;
        };
        if native::xp_opds_cover_taken() {
            self.cover.clear();
        }
        self.remove_cover();
        match cancelled {
            Some(true) => self.start(shell),
            Some(false) => self.download_book(shell, book),
            None => shell.fail(STR_MEMORY_ERROR, b""),
        }
    }
}
