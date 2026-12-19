//! The publication details page (openPublicationDetail). The page itself
//! stays the native DetailsActivity, created through the legacy launch with
//! a spec built here.
use super::*;
use crate::opds::{json::Publication, Arena};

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

/// The C view of DetailsSpec. Every field is borrowed for the create call.
#[repr(C)]
pub(crate) struct Launch {
    pub header: abi::Text,
    pub title: abi::Text,
    pub author: abi::Text,
    pub metadata: abi::Text,
    pub cover: abi::Text,
    pub status: abi::Text,
    pub copies: abi::Text,
    pub holds: abi::Text,
    pub heading: abi::Text,
    pub description: abi::Text,
    pub action: abi::Text,
}

fn wire(bytes: &[u8]) -> abi::Text {
    abi::Text::from_bytes(bytes)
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
        shell.begin_loading();
        // A loading repaint can still be using the SD font caches.
        self.release(shell);
        shell.release_font_caches();

        let mut publication = None;
        if have_self {
            if let Ok(p) = self.client().publication(&doc_url) {
                if !p.entry.title.is_empty() {
                    publication = Some(p);
                }
            }
        }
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
        self.load_cover(cover_base, &publication.entry.cover_href);

        let Some(info) = info(&publication) else {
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
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let launch = Launch {
            header: wire(header.bytes()),
            title: wire(&entry.title),
            author: wire(&entry.author),
            metadata: wire(metadata),
            cover: wire(self.cover.bytes()),
            status: wire(info.status),
            copies: wire(&info.copies),
            holds: wire(&info.holds),
            heading: wire(tr_bytes(STR_OPDS_ABOUT_BOOK)),
            description: wire(&entry.description),
            action: wire(action),
        };
        let pushed = app().is_some_and(|app| {
            let mut value =
                abi::Launch::new(abi::OPDS_DETAILS, abi::LaunchPayload::OpdsDetails(&launch));
            value.from_opds = 0;
            let object = unsafe { (app.legacy.create)(&value) };
            app.adopt(object).is_some_and(|owner| shell.push(owner))
        });
        if !pushed {
            log(Log::DetailsMemory, ptr::null(), ptr::null(), 0);
            self.start(shell);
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

    /// loadDetailCover.
    fn load_cover(&mut self, base: &[u8], href: &[u8]) {
        self.remove_cover();
        if href.is_empty() {
            return;
        }
        let Some(url) = self.resolve(base, href) else {
            return;
        };
        let png = url
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b".png") && w[0] == b'.');
        let tmp: &[u8] = if png {
            b"/.crosspoint/opds_cover.png"
        } else {
            b"/.crosspoint/opds_cover.jpg"
        };
        if free_heap() < 40_000 {
            log(Log::CoverHeap, ptr::null(), ptr::null(), 0);
            return;
        }
        let Ok(path) = Text::copy(tmp) else {
            return;
        };
        let client = self.client();
        let auth: Auth<'static> = unsafe { core::mem::transmute(client.download_auth(&url)) };
        let bearer;
        let mut headers: Vec<(&[u8], &[u8])> = Vec::new();
        if headers.try_reserve_exact(auth.headers.len() + 1).is_err() {
            return;
        }
        headers.extend_from_slice(auth.headers);
        if !auth.bearer.is_empty() {
            let mut value = Vec::new();
            if value.try_reserve_exact(7 + auth.bearer.len()).is_err() {
                return;
            }
            value.extend_from_slice(b"Bearer ");
            value.extend_from_slice(auth.bearer);
            bearer = value;
            headers.push((b"Authorization", &bearer));
        }
        let (user, pass) = (auth.username, auth.password);
        // Fields are borrowed from the client, which the transfer borrows too.
        let request = unsafe {
            Auth {
                username: &*ptr::from_ref(user),
                password: &*ptr::from_ref(pass),
                bearer: b"",
                headers: &*ptr::from_ref(&headers[..]),
            }
        };
        let result = client.http.download(&url, request, path.bytes());
        let code = match result {
            Ok(0) => {
                self.cover = path;
                return;
            }
            Ok(code) => code as i32,
            Err(_) => 2,
        };
        log(Log::CoverFailed, ptr::null(), ptr::null(), code);
        let p = c(&path);
        unsafe {
            if (IO.exists)(p) {
                (IO.remove)(p);
            }
        }
    }

    /// The details page returned.
    pub(super) fn details_returned(&mut self, shell: &Shell<Self>, result: ActivityResult) {
        let ActivityResult::Legacy(view) = result else {
            return;
        };
        let Some(book) = self.book.take() else {
            return;
        };
        if unsafe { (IO.cover_taken)() } {
            self.cover.clear();
        }
        self.remove_cover();
        let cancelled = unsafe { view.as_ref() }.is_none_or(|v| v.cancelled != 0);
        if cancelled {
            self.start(shell);
        } else {
            self.download_book(shell, book);
        }
    }
}
