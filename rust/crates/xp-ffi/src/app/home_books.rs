extern crate alloc;

use super::{
    abi,
    epub::book_owner::HomeCover,
    home_library::{self, Library},
    resources::{Identity, Recent, Text},
};
use crate::book_io::xtc::{xp_xtc_owner_generate, ImageLeaves};
use crate::xtc_owner::{
    self,
    abi::{XpXtcLeaves, XpXtcOwnerStorage},
};
use alloc::vec::Vec;
use core::{
    ffi::c_void,
    ptr::{self, NonNull},
};
use xp_core::i18n::ids::{STR_LIBRARY_REBUILDING, STR_LOADING_POPUP};
use xp_core::library::{format::Record, reader};
use xp_ui::scene::Rect;

pub(super) unsafe fn visit_recents(
    _services: &abi::Resources,
    sink: abi::BookSink,
    context: *mut c_void,
) {
    #[cfg(any(test, feature = "app-test"))]
    unsafe {
        (_services.recents_visit)(sink, context);
    }
    #[cfg(not(any(test, feature = "app-test")))]
    crate::settings::recent::visit(|fields| {
        let [path, title, author, cover] = fields.map(|s| abi::Text {
            data: s.data,
            len: s.len,
        });
        unsafe {
            sink(
                context,
                &abi::Book {
                    path,
                    title,
                    author,
                    cover,
                },
            ) != 0
        }
    });
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ThumbnailResult {
    Failed,
    Saved,
    OutOfMemory,
}

#[cfg(test)]
std::thread_local! {
    pub(super) static MOCK_THUMBNAIL: core::cell::Cell<fn() -> ThumbnailResult> =
        const { core::cell::Cell::new(|| panic!("unexpected cover generation")) };
}

#[repr(C)]
struct HomeXtcLeaves {
    parser: *const XpXtcLeaves,
    image: *const ImageLeaves,
    retry_oom: unsafe extern "C" fn() -> bool,
}

// The HAL file and the inline owner stay at their final address through drop.
// Progress and thumbnail generation borrow the same kind of parser envelope.
pub(super) struct Xtc {
    services: &'static abi::Resources,
    pub(super) parser: NonNull<c_void>,
    pub(super) owner: *mut XpXtcOwnerStorage,
    leaves: &'static HomeXtcLeaves,
}

impl Xtc {
    pub(super) fn open(services: &'static abi::Resources, path: &[u8]) -> Option<Self> {
        let mut owner = ptr::null_mut();
        let mut leaves = ptr::null();
        unsafe {
            let parser = NonNull::new((services.xtc_storage)(
                ptr::null_mut(),
                &mut owner,
                &mut leaves,
            ))?;
            let leaves = &*leaves.cast::<HomeXtcLeaves>();
            let owner = owner.cast();
            xtc_owner::xp_xtc_owner_init(owner, parser.as_ptr(), leaves.parser);
            let book = Self {
                services,
                parser,
                owner,
                leaves,
            };
            (xtc_owner::xp_xtc_owner_open(owner, path.as_ptr(), path.len()) == 0).then_some(book)
        }
    }

    pub(super) fn pages(&self) -> u32 {
        unsafe { xtc_owner::page_count(self.owner) }
    }

    pub(super) fn metadata(&self, path: &[u8]) -> Option<crate::library::builder::BookMetadata> {
        // Both strings remain live until the parser closes. Do not load chapters.
        let mut view = core::mem::MaybeUninit::uninit();
        unsafe {
            xtc_owner::xp_xtc_owner_view(self.owner, false, view.as_mut_ptr());
            let view = view.assume_init();
            let title = if view.title_len == 0 {
                xp_core::book::residual::xtc_title(path)
            } else {
                core::slice::from_raw_parts(view.title, view.title_len)
            };
            let author = core::slice::from_raw_parts(view.author, view.author_len);
            crate::library::builder::BookMetadata::copy(title, author)
        }
    }

    fn generate(&mut self, cache: abi::Text, height: i32) -> ThumbnailResult {
        let mut oom = false;
        unsafe {
            let retry = (self.leaves.retry_oom)();
            if xp_xtc_owner_generate(
                self.owner,
                &*self.leaves.image,
                cache.data,
                cache.len,
                true,
                height,
                &mut oom,
            ) {
                ThumbnailResult::Saved
            } else if retry && oom {
                ThumbnailResult::OutOfMemory
            } else {
                ThumbnailResult::Failed
            }
        }
    }
}

impl Drop for Xtc {
    fn drop(&mut self) {
        unsafe {
            xtc_owner::xp_xtc_owner_drop(self.owner);
            (self.services.xtc_storage)(self.parser.as_ptr(), ptr::null_mut(), ptr::null_mut());
        }
    }
}

struct Book<'a> {
    path: &'a Text,
    kind: abi::BookKind,
    xtc: Option<Xtc>,
    cover: HomeCover,
    object: NonNull<c_void>,
    services: &'static abi::Resources,
}

impl<'a> Book<'a> {
    fn open(
        services: &'static abi::Resources,
        kind: abi::BookKind,
        path: &'a Text,
    ) -> Option<Self> {
        Some(Self {
            path,
            kind,
            xtc: None,
            cover: HomeCover::default(),
            object: NonNull::new(unsafe { (services.book_open)(kind, path.wire()) })?,
            services,
        })
    }

    fn thumbnail(&self, height: i32) -> Option<Text> {
        use super::epub::book_owner::{companion, decimal};
        let mut check = 0;
        let cache =
            unsafe { (self.services.book_cache)(self.object.as_ptr(), &mut check).bytes()? };
        if height == 0 && check != 0 && companion(self.path, self.services).ok()?.is_empty() {
            return Some(Text::default());
        }
        let mut path = Text::default();
        if height > 0 {
            path.assign_parts(&[
                cache,
                b"/thumb_",
                decimal(height as u64, &mut [0; 20]),
                b".bmp",
            ])
            .ok()?;
        } else {
            path.assign_parts(&[cache, b"/thumb_[HEIGHT].bmp"]).ok()?;
        }
        Some(path)
    }

    fn prepare_thumbnail(&mut self) -> bool {
        if self.kind == abi::BOOK_XTC {
            self.xtc = Xtc::open(self.services, self.path.bytes());
            return self.xtc.is_some();
        }
        // book_open already resolved the cache identity, including any migration.
        let cache = unsafe { (self.services.book_cache)(self.object.as_ptr(), &mut 0) };
        let cache = (unsafe { cache.bytes() }).and_then(|bytes| Text::copy(bytes).ok());
        if let (Some(app), Some(cache)) = (super::app(), cache) {
            self.cover = HomeCover::load(
                self.path,
                &cache,
                self.services,
                app.epub,
                app.runtime.now_ms,
            );
        }
        true
    }

    fn generate(&mut self, height: i32) -> ThumbnailResult {
        if self.kind == abi::BOOK_XTC {
            let Some(xtc) = &mut self.xtc else {
                return ThumbnailResult::Failed;
            };
            let cache = unsafe { (self.services.book_cache)(self.object.as_ptr(), &mut 0) };
            return xtc.generate(cache, height);
        }
        #[cfg(test)]
        return MOCK_THUMBNAIL.with(|generate| generate.get()());
        #[cfg(all(not(test), feature = "app-test"))]
        return ThumbnailResult::Failed;
        #[cfg(not(any(test, feature = "app-test")))]
        {
            let Some(app) = super::app() else {
                return ThumbnailResult::Failed;
            };
            // XTC returned above. The reflowable book and its protection stay
            // with this owner across both attempts.
            unsafe {
                self.cover.generate(
                    self.path,
                    self.services,
                    self.object.as_ptr(),
                    height,
                    app.epub,
                    app.runtime.now_ms,
                    None,
                )
            }
        }
    }
}

impl Drop for Book<'_> {
    fn drop(&mut self) {
        drop(self.xtc.take());
        unsafe { (self.services.book_close)(self.object.as_ptr()) };
    }
}

pub struct Loaded {
    pub identities: Vec<Identity>,
    pub covers: Vec<Text>,
    pub continuing: bool,
    pub progress: i32,
}

struct Collection {
    identities: Vec<Identity>,
    covers: Vec<Text>,
    limit: usize,
    services: &'static abi::Resources,
    failed: bool,
}

impl Collection {
    fn push(&mut self, recent: Recent) {
        // Both arrays were reserved together before visiting native records.
        self.identities.push(recent.identity);
        self.covers.push(recent.cover);
    }

    unsafe extern "C" fn recent(context: *mut c_void, book: *const abi::Book) -> u8 {
        let this = unsafe { &mut *context.cast::<Self>() };
        if this.identities.len() >= this.limit {
            return 0;
        }
        let Some(book) = (unsafe { book.as_ref() }) else {
            this.failed = true;
            return 0;
        };
        if unsafe { (this.services.recent_missing)(book.path) } != 0 {
            return 1;
        }
        let Some(book) = (unsafe { Recent::copy(book) }) else {
            this.failed = true;
            return 0;
        };
        this.push(book);
        1
    }

    #[inline(never)]
    fn fill_library(&mut self, metadata: bool) {
        if self.identities.len() >= self.limit {
            return;
        }
        let Some(mut library) = Library::open(self.services) else {
            return;
        };
        let mut header = library.header();
        if header.is_none() {
            drop(library);
            unsafe {
                self.services
                    .popup_draw(self.services.translate(STR_LIBRARY_REBUILDING))
            };
            if !home_library::rebuild(self.services, metadata) {
                return;
            }
            let Some(reopened) = Library::open(self.services) else {
                return;
            };
            library = reopened;
            header = library.header();
        }
        let Some(header) = header else { return };
        let mut record = Record::default();
        for row in 0..header.books {
            if self.identities.len() >= self.limit || library.oom {
                break;
            }
            const RECENT_DESC: u8 = 1;
            let ordinal = reader::ordinal(&header, &mut library, RECENT_DESC, row);
            if !reader::record(&header, &mut library, ordinal, &mut record)
                || !reader::path(&header, &mut library, &record)
            {
                continue;
            }
            let Some(path) = library.text() else { break };
            if self
                .identities
                .iter()
                .any(|existing| existing.path.bytes() == path.bytes())
                || unsafe { (self.services.recent_missing)(path.wire()) } != 0
            {
                continue;
            }
            if (!reader::blob(&header, &mut library, &record, 1) || library.empty())
                && !reader::name(&header, &mut library, &record, false)
            {
                continue;
            }
            let Some(title) = library.text() else { break };
            let author = if reader::blob(&header, &mut library, &record, 0) {
                let Some(author) = library.text() else { break };
                author
            } else {
                Text::default()
            };
            if library.failed || library.oom {
                break;
            }
            self.push(Recent {
                identity: Identity {
                    path,
                    title,
                    author,
                },
                cover: Text::default(),
            });
        }
    }
}

pub fn load(
    services: &'static abi::Resources,
    settings: abi::HomeSettings,
    limit: usize,
    lyra: bool,
) -> Option<Loaded> {
    let mut collection = Collection {
        identities: Vec::new(),
        covers: Vec::new(),
        limit,
        services,
        failed: false,
    };
    collection.identities.try_reserve_exact(limit).ok()?;
    collection.covers.try_reserve_exact(limit).ok()?;
    unsafe {
        visit_recents(
            services,
            Collection::recent,
            (&mut collection as *mut Collection).cast(),
        )
    };
    if collection.failed {
        return None;
    }
    let continuing = !collection.identities.is_empty();
    if settings.grid != 0 {
        collection.fill_library(settings.library_metadata != 0);
    }
    let progress = if (settings.grid != 0 || lyra) && continuing {
        super::epub::book_owner::home_progress::load(services, &collection.identities[0].path)
            .unwrap_or(-1)
    } else {
        -1
    };
    Some(Loaded {
        identities: collection.identities,
        covers: collection.covers,
        continuing,
        progress,
    })
}

pub fn book_kind(path: &[u8]) -> Option<abi::BookKind> {
    let suffix = |ending: &[u8]| {
        path.get(path.len().saturating_sub(ending.len())..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(ending))
    };
    if [b".epub".as_slice(), b".txt", b".md"]
        .iter()
        .any(|s| suffix(s))
    {
        Some(abi::BOOK_REFLOWABLE)
    } else if suffix(b".xtc") || suffix(b".xtch") {
        Some(abi::BOOK_XTC)
    } else {
        None
    }
}

pub fn thumbnail(services: &abi::Resources, base: &Text, height: i32) -> Option<Text> {
    Text::receive(|sink, context| unsafe {
        (services.thumbnail_path)(base.wire(), height, sink, context)
    })
}

fn exists(services: &abi::Resources, path: &Text) -> bool {
    unsafe { (services.path_exists)(path.wire()) != 0 }
}

pub(super) fn grid_cover(
    services: &'static abi::Resources,
    identity: &Identity,
    cover: &mut Text,
    height: i32,
    popup: &mut Option<Rect>,
) -> bool {
    if !cover.is_empty()
        && thumbnail(services, cover, height).is_some_and(|path| exists(services, &path))
    {
        return true;
    }
    let Some(kind) = book_kind(identity.path.bytes()) else {
        return false;
    };
    let Some(mut book) = Book::open(services, kind, &identity.path) else {
        return true;
    };
    let Some(base) = book.thumbnail(0) else {
        return true;
    };
    *cover = base;
    if cover.is_empty() {
        return false;
    }
    if book
        .thumbnail(height)
        .is_some_and(|path| exists(services, &path))
    {
        return true;
    }
    if popup.is_none() {
        let rect = unsafe { services.popup_draw(services.translate(STR_LOADING_POPUP)) };
        unsafe { services.popup_progress(rect, 0) };
        *popup = Some(rect);
    }
    // The reflowable grid always generates from source, without probing book.bin.
    (kind == abi::BOOK_REFLOWABLE || book.prepare_thumbnail())
        && book.generate(height) == ThumbnailResult::Saved
}

pub fn load_cover(
    services: &'static abi::Resources,
    identity: &Identity,
    cover: &mut Text,
    height: i32,
    index: usize,
    count: usize,
    popup: &mut Option<Rect>,
    before_generate: impl FnOnce(),
    invalidate: impl FnOnce(),
) -> bool {
    if cover.is_empty() {
        return true;
    }
    let Some(path) = thumbnail(services, cover, height) else {
        return true;
    };
    if exists(services, &path) {
        return true;
    }
    let Some(kind) = book_kind(identity.path.bytes()) else {
        return true;
    };
    let Some(mut book) = Book::open(services, kind, &identity.path) else {
        return true;
    };
    if !book.prepare_thumbnail() {
        return true;
    }
    let rect = *popup.get_or_insert_with(|| unsafe {
        services.popup_draw(services.translate(STR_LOADING_POPUP))
    });
    unsafe { services.popup_progress(rect, (10 + index * (90 / count)) as i32) };
    before_generate();
    // A deleted cache leaves the book itself as the only source of cover metadata.
    let mut result = book.generate(height);
    if result == ThumbnailResult::OutOfMemory {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        unsafe {
            crate::font_runtime::release(services.font_owner.get().cast(), 1);
        }
        result = book.generate(height);
        if result == ThumbnailResult::OutOfMemory {
            return false;
        }
    }
    if result == ThumbnailResult::Failed {
        cover.clear();
    } else if kind == abi::BOOK_REFLOWABLE {
        let Some(base) = book.thumbnail(0) else {
            return false;
        };
        *cover = base;
    }
    if result == ThumbnailResult::Failed || kind == abi::BOOK_REFLOWABLE {
        #[cfg(any(test, feature = "app-test"))]
        let recent = abi::Book {
            path: identity.path.wire(),
            title: identity.title.wire(),
            author: identity.author.wire(),
            cover: cover.wire(),
        };
        #[cfg(any(test, feature = "app-test"))]
        unsafe {
            (services.recent_update)(&recent)
        };
        #[cfg(not(any(test, feature = "app-test")))]
        crate::settings::recent::update([
            identity.path.bytes(),
            identity.title.bytes(),
            identity.author.bytes(),
            cover.bytes(),
        ]);
    }
    invalidate();
    true
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use alloc::{boxed::Box, vec};
    use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

    static IO_FAILED: AtomicBool = AtomicBool::new(false);
    static METADATA_READS: AtomicU8 = AtomicU8::new(0);

    pub unsafe extern "C" fn library_open() -> *mut c_void {
        core::ptr::NonNull::<u8>::dangling().as_ptr().cast()
    }
    pub unsafe extern "C" fn library_count(_: *mut c_void, header: *mut u8) -> u64 {
        use xp_core::library::format::{layout, Header};
        let mut h = Header {
            books: 3,
            folders: 1,
            ..Header::default()
        };
        layout(&mut h, 2, 96);
        unsafe { header.cast::<Header>().write_unaligned(h) };
        u64::from(h.size)
    }
    pub unsafe extern "C" fn library_close(_: *mut c_void, rejection: u8) {
        assert_eq!(rejection, 0);
    }
    pub unsafe extern "C" fn recent_missing(path: abi::Text) -> u8 {
        u8::from(unsafe { path.bytes() } == Some(b"/missing".as_slice()))
    }
    pub unsafe extern "C" fn library_row(
        _: *mut c_void,
        offset: u32,
        data: *mut u8,
        len: usize,
    ) -> u8 {
        let out = unsafe { core::slice::from_raw_parts_mut(data, len) };
        let names = [b"duplicate".as_slice(), b"missing", b"valid"];
        match offset {
            512 => out[0] = 1,
            513 => out[0] = b'/',
            1024..1536 => {
                let row = (offset - 1024) / 128;
                let record = Record {
                    name_off: row * 32,
                    name_len: names[row as usize].len() as u8,
                    ..Record::default()
                };
                unsafe { data.cast::<Record>().write_unaligned(record) };
            }
            1542..1548 => out.copy_from_slice(&((1546 - offset) as u16 / 2).to_le_bytes()),
            2048..2144 => {
                let row = (offset - 2048) / 32;
                let field = (offset - 2048) % 32;
                if field == 8 {
                    out.copy_from_slice(names[row as usize]);
                } else {
                    METADATA_READS.fetch_or(1 << row, Ordering::Relaxed);
                    match (row, field) {
                        (2, 13) => out[0] = 0,
                        (2, 14) => out[0] = 11,
                        (2, 15) => out.copy_from_slice(b"Valid title"),
                        _ => {
                            IO_FAILED.store(true, Ordering::Relaxed);
                            return 0;
                        }
                    }
                }
            }
            _ => return 0,
        }
        1
    }

    #[test]
    fn duplicate_and_missing_rows_do_not_read_corrupt_metadata() {
        IO_FAILED.store(false, Ordering::Relaxed);
        METADATA_READS.store(0, Ordering::Relaxed);
        let services_owner = super::super::stable_owner::StableOwner::from(Box::new(
            super::super::test_resources::resources(),
        ));
        // The collection drops before its fake resource table.
        let services = unsafe { services_owner.pointer().as_ref() };
        let mut collection = Collection {
            identities: vec![Identity {
                path: Text::copy(b"/duplicate").unwrap(),
                title: Text::default(),
                author: Text::default(),
            }],
            covers: vec![Text::default()],
            limit: 3,
            services,
            failed: false,
        };
        collection.identities.reserve_exact(2);
        collection.covers.reserve_exact(2);
        collection.fill_library(true);
        assert!(!IO_FAILED.load(Ordering::Relaxed));
        assert_eq!(METADATA_READS.load(Ordering::Relaxed), 1 << 2);
        assert_eq!(collection.identities.len(), 2);
        assert_eq!(collection.identities[1].path.bytes(), b"/valid");
        assert_eq!(collection.identities[1].title.bytes(), b"Valid title");
        assert_eq!(collection.covers.len(), 2);
    }
}

#[cfg(all(feature = "chapter-test", not(feature = "app-test")))]
impl Xtc {
    pub(super) fn sleep_cover(&mut self, cache: &Text) -> bool {
        let path = cache.wire();
        // Full size. Sleep neither requests a thumbnail nor retries on shortage.
        unsafe {
            xp_xtc_owner_generate(
                self.owner,
                &*self.leaves.image,
                path.data,
                path.len,
                false,
                0,
                ptr::null_mut(),
            )
        }
    }
}
