extern crate alloc;

#[cfg(feature = "app-test")]
use super::test_support::legacy_book::LegacyBookServices;
use super::{
    abi, app_abi,
    book_owner::{queries, LoadError, ReaderBook},
    Text,
};
use core::{ffi::c_void, ptr::NonNull};

// Firmware has one implementation. The alternative type exists only for frozen
// synthetic session inputs, never for actual-owner composition or qualification.
#[cfg(feature = "app-test")]
pub(super) enum Loaded {
    Reader(NonNull<c_void>),
    Legacy {
        handle: NonNull<c_void>,
        services: &'static LegacyBookServices,
        path: Text,
        inline: bool,
    },
}

pub(super) enum Factory {
    Reader,
    #[cfg(feature = "app-test")]
    Legacy(&'static LegacyBookServices),
}

pub(super) enum Pending {
    Reader(Text),
    #[cfg(feature = "app-test")]
    Legacy {
        handle: Option<NonNull<c_void>>,
        services: &'static LegacyBookServices,
    },
}

const CACHE_ROOT: &[u8] = b"/.crosspoint";

pub(in crate::app) fn find_cache_path(
    path: &Text,
    leaves: &'static abi::XpEpubLeaves,
    resources: &'static app_abi::Resources,
) -> Option<Text> {
    cache_identity(path, leaves, resources).map(|(cache, _)| cache)
}

pub(super) fn cache_identity(
    path: &Text,
    leaves: &'static abi::XpEpubLeaves,
    resources: &'static app_abi::Resources,
) -> Option<(Text, bool)> {
    use crate::app::{
        clippings::io::{File, Io, Mode},
        clippings_native::Native,
    };
    use xp_core::book::cache_key;
    let hash = leaves.path_hash(path.bytes());
    let mut legacy = Text::default();
    let mut buf = [0; cache_key::MAX_LEN];
    legacy
        .assign_parts(&[CACHE_ROOT, cache_key::key(hash, false, &mut buf)])
        .ok()?;
    let physical = unsafe { leaves.clipping_physical.as_ref() };
    #[cfg(feature = "app-test")]
    if physical.is_none() {
        return Some((legacy, false));
    }
    let io = Native {
        leaves,
        resources,
        physical: physical?,
    };
    let identity = io
        .open(path.bytes(), Mode::Read)
        .map(|file| file.identity());
    let identified = identity.is_some();
    let mut current = Text::default();
    let mut key = [0; cache_key::IDENTIFIED_MAX];
    current
        .assign_parts(&[
            CACHE_ROOT,
            cache_key::identified(hash, identity.unwrap_or_default(), &mut key),
        ])
        .ok()?;
    let selected = cache_key::use_current(
        &current,
        &legacy,
        identified,
        |path| resources.exists(path),
        |path| {
            let mut sections = Text::default();
            sections.assign_parts(&[path.bytes(), b"/sections"])?;
            Ok::<_, alloc::collections::TryReserveError>(
                !resources.exists(&sections) || leaves.remove_tree(&sections),
            )
        },
        |from, to| leaves.rename(from, to),
    )
    .ok()?;
    Some((if selected { current } else { legacy }, identified))
}

impl Factory {
    pub(super) fn open(
        &self,
        path: &Text,
        leaves: &'static abi::XpEpubLeaves,
        resources: &'static app_abi::Resources,
    ) -> Option<Pending> {
        match self {
            Self::Reader => find_cache_path(path, leaves, resources).map(Pending::Reader),
            #[cfg(feature = "app-test")]
            Self::Legacy(services) => Some(Pending::Legacy {
                handle: Some(NonNull::new(unsafe { (services.book_open)(path.wire()) })?),
                services,
            }),
        }
    }
}

impl Pending {
    pub(super) fn cache_file(&self) -> Option<Text> {
        let mut path = Text::default();
        match self {
            Self::Reader(cache) => path.assign_parts(&[cache.bytes(), b"/book.bin"]).ok()?,
            #[cfg(feature = "app-test")]
            Self::Legacy { handle, services } => {
                let cache = Text::receive(|sink, context| unsafe {
                    (services.book_cache_path)(handle.unwrap().as_ptr(), sink, context)
                })?;
                path.assign_parts(&[cache.bytes(), b"/book.bin"]).ok()?;
            }
        }
        Some(path)
    }

    pub(super) fn load(
        &mut self,
        path: &mut Text,
        resources: &'static app_abi::Resources,
        leaves: &'static abi::XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
        skip_css: bool,
    ) -> Result<NonNull<c_void>, LoadError> {
        match self {
            Self::Reader(cache) => {
                let book = ReaderBook::load(
                    path,
                    core::mem::take(cache),
                    resources,
                    leaves,
                    now,
                    true,
                    skip_css,
                )?;
                let raw = ReaderBook::into_raw(book);
                #[cfg(all(feature = "vector-fonts", not(feature = "app-test")))]
                if !skip_css {
                    unsafe {
                        ReaderBook::open_publisher(raw);
                    }
                }
                #[cfg(feature = "app-test")]
                {
                    let Ok(loaded) = allocate(Loaded::Reader(raw)) else {
                        unsafe {
                            *path = ReaderBook::take_path(raw);
                            ReaderBook::close(raw)
                        };
                        return Err(LoadError::OutOfMemory);
                    };
                    unsafe { assert_real(loaded) };
                    Ok(loaded)
                }
                #[cfg(not(feature = "app-test"))]
                Ok(raw)
            }
            #[cfg(feature = "app-test")]
            Self::Legacy { handle, services } => {
                let native = handle.unwrap();
                if unsafe { (services.book_load)(native.as_ptr(), 1, u8::from(skip_css)) } == 0 {
                    return Err(LoadError::Failed);
                }
                let entry_path = core::mem::take(path);
                let loaded = match allocate(Loaded::Legacy {
                    handle: native,
                    services,
                    path: entry_path,
                    inline: false,
                }) {
                    Ok(loaded) => loaded,
                    Err(Loaded::Legacy {
                        path: entry_path, ..
                    }) => {
                        *path = entry_path;
                        return Err(LoadError::OutOfMemory);
                    }
                    Err(Loaded::Reader(_)) => unreachable!(),
                };
                *handle = None;
                Ok(loaded)
            }
        }
    }

    pub(super) fn error(&self, error: LoadError) -> LoadError {
        #[cfg(feature = "app-test")]
        if let Self::Legacy {
            handle: Some(handle),
            services,
        } = self
        {
            if let Some(message) = Text::receive(|sink, context| unsafe {
                (services.book_protection_error)(handle.as_ptr(), sink, context)
            }) {
                return LoadError::Protection(super::book_owner::OpenError::Message(message));
            }
        }
        error
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        #[cfg(feature = "app-test")]
        if let Self::Legacy {
            handle: Some(handle),
            services,
        } = self
        {
            unsafe { (services.book_close)(handle.as_ptr()) };
        }
    }
}

#[cfg(feature = "app-test")]
fn allocate(value: Loaded) -> Result<NonNull<c_void>, Loaded> {
    let Some(raw) = NonNull::new(
        unsafe { alloc::alloc::alloc(core::alloc::Layout::new::<Loaded>()) }.cast::<Loaded>(),
    ) else {
        return Err(value);
    };
    unsafe { raw.as_ptr().write(value) };
    Ok(raw.cast())
}

#[cfg(feature = "app-test")]
pub(super) unsafe fn bind_legacy_fixture(
    owner: *mut super::EpubSession,
    handle: *mut c_void,
    services: &'static LegacyBookServices,
) {
    let access = unsafe { (*owner).borrowed_resources() };
    assert!(unsafe { (*owner).book(&access) }.is_none());
    let Some(handle) = NonNull::new(handle) else {
        return;
    };
    let pending = unsafe { (*owner).path.get() };
    let slot = unsafe { (*owner).legacy_fixture.get().cast::<Loaded>() };
    unsafe {
        slot.write(Loaded::Legacy {
            handle,
            services,
            path: core::mem::take(&mut *pending),
            inline: true,
        });
        (*owner).set_book(&access, NonNull::new(slot.cast()));
    }
}

#[cfg(feature = "app-test")]
pub(super) unsafe fn publish_legacy_fixture(
    owner: alloc::boxed::Box<super::EpubSession>,
    handle: *mut c_void,
    services: &'static LegacyBookServices,
) -> *mut c_void {
    // Publish from the final allocation; no Box reborrow follows the inline pointer.
    let raw = alloc::boxed::Box::into_raw(owner);
    unsafe { bind_legacy_fixture(raw, handle, services) };
    raw.cast()
}

#[cfg(feature = "app-test")]
unsafe fn take_loaded(raw: NonNull<c_void>) -> Loaded {
    let slot = raw.cast::<Loaded>().as_ptr();
    if matches!(unsafe { &*slot }, Loaded::Legacy { inline: true, .. }) {
        unsafe { slot.read() }
    } else {
        unsafe { *alloc::boxed::Box::from_raw(slot) }
    }
}

#[cfg(feature = "app-test")]
impl super::EpubSession {
    // Fixtures own synthetic handles externally. Reborrow inline storage from the
    // current owner, since Box reclamation invalidates its published raw pointer.
    pub(super) unsafe fn discard_legacy_fixture(&self) {
        let access = unsafe { self.borrowed_resources() };
        let Some(book) = self.take_book(&access) else {
            return;
        };
        let slot = self.legacy_fixture.get().cast::<Loaded>();
        let value = if book.as_ptr() == slot.cast() {
            unsafe { slot.read() }
        } else {
            unsafe { take_loaded(book) }
        };
        let Loaded::Legacy { path, inline, .. } = value else {
            panic!("fixture teardown cannot discard a ReaderBook");
        };
        if inline {
            unsafe { *self.path.get() = path };
        }
    }
}

#[cfg(feature = "app-test")]
impl Drop for super::EpubSession {
    fn drop(&mut self) {
        unsafe { self.discard_legacy_fixture() };
    }
}

pub(super) unsafe fn close(raw: NonNull<c_void>) {
    #[cfg(feature = "app-test")]
    {
        let loaded = unsafe { take_loaded(raw) };
        match loaded {
            Loaded::Reader(book) => unsafe { ReaderBook::close(book) },
            Loaded::Legacy {
                handle, services, ..
            } => unsafe { (services.book_close)(handle.as_ptr()) },
        }
    }
    #[cfg(not(feature = "app-test"))]
    unsafe {
        ReaderBook::close(raw)
    };
}

pub(super) unsafe fn take_path(raw: NonNull<c_void>) -> Text {
    #[cfg(feature = "app-test")]
    {
        // Field access ends before any native callback. This operation only moves text.
        match unsafe { &mut *raw.cast::<Loaded>().as_ptr() } {
            Loaded::Reader(book) => unsafe { ReaderBook::take_path(*book) },
            Loaded::Legacy { path, .. } => core::mem::take(path),
        }
    }
    #[cfg(not(feature = "app-test"))]
    unsafe {
        ReaderBook::take_path(raw)
    }
}

pub(super) unsafe fn bind_images(
    raw: NonNull<c_void>,
    _leaves: &'static abi::XpEpubLeaves,
) -> bool {
    #[cfg(feature = "app-test")]
    {
        match unsafe { &*raw.cast::<Loaded>().as_ptr() } {
            Loaded::Reader(book) => {
                unsafe {
                    queries::bind_images(book.as_ptr());
                    crate::assets::xp_assets_image_reset(false);
                }
                true
            }
            Loaded::Legacy {
                handle, services, ..
            } => {
                unsafe {
                    crate::assets::xp_assets_image_reset(false);
                    (services.book_install_extractor)(handle.as_ptr())
                };
                true
            }
        }
    }
    #[cfg(not(feature = "app-test"))]
    {
        unsafe { set_extractor(Some(raw)) };
        unsafe { crate::assets::xp_assets_image_reset(false) };
        true
    }
}

#[cfg(feature = "app-test")]
pub(super) unsafe fn fixture_child_book(raw: *mut c_void) -> *mut c_void {
    match unsafe { &*raw.cast::<Loaded>() } {
        Loaded::Reader(book) => book.as_ptr(),
        Loaded::Legacy { handle, .. } => handle.as_ptr(),
    }
}

pub(super) unsafe fn path_text<'a>(raw: *mut c_void) -> &'a Text {
    #[cfg(feature = "app-test")]
    {
        match unsafe { &*raw.cast::<Loaded>() } {
            Loaded::Reader(book) => unsafe { queries::path_text(book.as_ptr()) },
            Loaded::Legacy { path, .. } => path,
        }
    }
    #[cfg(not(feature = "app-test"))]
    unsafe {
        queries::path_text(raw)
    }
}

// A real book can be queried directly while its owner lends it. The raw
// session queries below also accept legacy handles, which have a different ABI.
pub(super) fn reader_spine_count(book: &ReaderBook) -> i32 {
    book.spine_count()
}

pub(super) fn reader_size(book: &ReaderBook) -> u32 {
    book.book_size()
}

pub(super) use queries::Field;

enum Source<'a> {
    Reader(&'a ReaderBook),
    #[cfg(feature = "app-test")]
    Legacy(NonNull<c_void>, &'static LegacyBookServices),
}

// The session owns the handle throughout a synchronous visit. Only the test
// factory can wrap it in Loaded. The caller cannot return a borrow of Source.
fn visit<R>(raw: NonNull<c_void>, use_book: impl FnOnce(Source<'_>) -> R) -> R {
    #[cfg(feature = "app-test")]
    // SAFETY: The test factory stores a live Loaded wrapper until session close.
    let raw = match unsafe { &*raw.cast::<Loaded>().as_ptr() } {
        Loaded::Reader(book) => *book,
        Loaded::Legacy {
            handle, services, ..
        } => return use_book(Source::Legacy(*handle, services)),
    };
    // SAFETY: Only a real session handle reaches here and the visit cannot retain it.
    let book = unsafe { queries::owner(raw.as_ptr()) };
    use_book(Source::Reader(book))
}

pub(super) fn with_book_text<R>(
    book: NonNull<c_void>,
    field: Field,
    use_text: impl FnOnce(&[u8]) -> R,
) -> Option<R> {
    visit(book, |source| match source {
        Source::Reader(reader) => Some(use_text(reader.text(field))),
        #[cfg(feature = "app-test")]
        Source::Legacy(handle, services) => {
            let read = match field {
                Field::Title => services.book_title,
                Field::Author => services.book_author,
                Field::Language => services.book_language,
                Field::Path => services.book_path,
            };
            super::book::with_text(
                // SAFETY: The test service uses the live sink only during this read.
                |sink, context| unsafe { read(handle.as_ptr(), sink, context) },
                // SAFETY: The text loan is consumed before the sink returns.
                |text| unsafe { text.bytes() }.map(use_text),
            )
            .flatten()
        }
    })
}

pub(super) struct Toc<'a> {
    pub title: Option<&'a [u8]>,
    pub anchor: Option<&'a [u8]>,
    pub spine: i32,
    pub level: i32,
}

// A failed read skips the visitor. A failed copy enters it and returns false.
// Both are observable by the chapter and bookmark list caches.
pub(super) fn with_toc(
    book: NonNull<c_void>,
    index: i32,
    use_row: impl FnOnce(Toc<'_>) -> bool,
) -> bool {
    visit(book, |source| match source {
        Source::Reader(reader) => {
            let Some(row) = queries::toc_row(reader, index) else {
                return false;
            };
            use_row(Toc {
                title: Some(row.title.bytes()),
                anchor: Some(&row.anchor),
                spine: i32::from(row.spine_index),
                level: i32::from(row.level),
            })
        }
        #[cfg(feature = "app-test")]
        Source::Legacy(handle, services) => {
            unsafe extern "C" fn receive<F: FnOnce(Toc<'_>) -> bool>(
                context: *mut c_void,
                row: *const abi::XpEpubToc,
            ) -> u8 {
                // SAFETY: The test visitor receives a null or a row lent for this call.
                let Some(row) = (unsafe { row.as_ref() }) else {
                    return 0;
                };
                // SAFETY: The synchronous call below passes exclusive access to this slot.
                let visit = unsafe { &mut *context.cast::<Option<F>>() }
                    .take()
                    .expect("one TOC row");
                u8::from(visit(Toc {
                    // SAFETY: The test row owns its title for this visit.
                    title: unsafe { row.title.bytes() },
                    // SAFETY: The anchor loan ends when the visitor returns.
                    anchor: unsafe { row.anchor.bytes() },
                    spine: row.spine,
                    level: row.level,
                }))
            }
            fn legacy<F: FnOnce(Toc<'_>) -> bool>(
                handle: NonNull<c_void>,
                services: &LegacyBookServices,
                index: i32,
                visit: F,
            ) -> bool {
                let mut visit = Some(visit);
                // SAFETY: The test book calls receive synchronously with the live slot.
                unsafe {
                    (services.book_toc)(
                        handle.as_ptr(),
                        index,
                        receive::<F>,
                        core::ptr::addr_of_mut!(visit).cast(),
                    ) != 0
                }
            }
            legacy(handle, services, index, use_row)
        }
    })
}

pub(super) fn with_spine_href(book: NonNull<c_void>, index: i32, mut use_href: impl FnMut(&[u8])) {
    visit(book, |source| match source {
        Source::Reader(reader) => {
            if let Some(href) = reader.spine_href(index) {
                use_href(&href);
            }
        }
        #[cfg(feature = "app-test")]
        Source::Legacy(handle, services) => {
            unsafe extern "C" fn receive(context: *mut c_void, row: *const abi::XpEpubSpine) -> u8 {
                // SAFETY: book_spine receives this exclusive visitor slot below.
                let visit = unsafe { &mut *context.cast::<&mut dyn FnMut(&[u8])>() };
                // SAFETY: The test spine sink requires a live row for this call.
                let href = unsafe { (*row).href };
                // SAFETY: Its bytes remain borrowed only through the visitor.
                visit(unsafe { href.bytes() }.unwrap_or_default());
                1
            }
            let mut visit: &mut dyn FnMut(&[u8]) = &mut use_href;
            // SAFETY: The test handle and visitor stay live for the synchronous read.
            unsafe {
                (services.book_spine)(
                    handle.as_ptr(),
                    index,
                    receive,
                    core::ptr::addr_of_mut!(visit).cast(),
                )
            };
        }
    });
}

macro_rules! query {
    ($name:ident, $legacy:ident, ($($arg:ident: $type:ty),*) -> $result:ty) => {
        query!($name, $legacy, ($($arg: $type),*) -> $result, core::convert::identity);
    };
    ($name:ident, $legacy:ident, ($($arg:ident: $type:ty),*) -> $result:ty, $convert:path) => {
        pub(super) unsafe fn $name(raw: *mut c_void, $($arg: $type),*) -> $result {
            #[cfg(feature = "app-test")]
            {
                match unsafe { &*raw.cast::<Loaded>() } {
                    Loaded::Reader(book) => unsafe { queries::$name(book.as_ptr(), $($arg),*) },
                    Loaded::Legacy { handle, services, .. } => $convert(unsafe { (services.$legacy)(handle.as_ptr(), $($arg),*) }),
                }
            }
            #[cfg(not(feature = "app-test"))]
            unsafe { queries::$name(raw, $($arg),*) }
        }
    }
}
query!(size, book_size, () -> u32);
query!(spine_count, book_spine_count, () -> i32);
query!(toc_count, book_toc_count, () -> i32);
query!(toc_for_spine, book_toc_for_spine, (index: i32) -> Option<i32>, super::test_support::lifetime::legacy_reference);
query!(cumulative_size, book_cumulative_size, (index: i32) -> Option<u32>, super::test_support::legacy_size);
query!(spine_for_size, book_spine_for_size, (bytes: u32) -> i32);
query!(text_reference, book_text_reference, () -> Option<i32>, super::test_support::lifetime::legacy_reference);
query!(progress, book_progress, (spine: i32, fraction: f32) -> Option<f32>, super::test_support::legacy_progress);
query!(resolve_href, book_resolve_href, (href: app_abi::Text) -> i32);
query!(setup_cache, book_setup_cache, () -> ());
query!(clear_cache, book_clear_cache, () -> ());
#[cfg(feature = "app-test")]
query!(toc, book_toc, (index: i32, sink: abi::XpEpubTocSink, context: *mut c_void) -> u8);
query!(path, book_path, (sink: app_abi::TextSink, context: *mut c_void) -> u8);
query!(cache_path, book_cache_path, (sink: app_abi::TextSink, context: *mut c_void) -> u8);

pub(super) unsafe fn load_clippings(raw: *mut c_void, _leaves: &'static abi::XpEpubLeaves) -> bool {
    #[cfg(feature = "app-test")]
    let raw = match unsafe { &*raw.cast::<Loaded>() } {
        Loaded::Reader(book) => book.as_ptr(),
        Loaded::Legacy {
            handle, services, ..
        } => return unsafe { (services.clippings_load)(handle.as_ptr()) != 0 },
    };
    let value = unsafe { queries::book_view(raw) };
    let Some(app) = crate::app::app() else {
        return false;
    };
    let loaded = app
        .clippings
        .with(|store| {
            store.load(
                unsafe { value.path.bytes() }.unwrap_or_default(),
                unsafe { value.title.bytes() }.unwrap_or_default(),
                unsafe { value.author.bytes() }.unwrap_or_default(),
                b"epub",
            )
        })
        .unwrap_or(false);
    #[cfg(feature = "app-test")]
    if let Some(observe) = app.clipping_loaded_observer.get() {
        unsafe { observe(&value, loaded as u8) };
    }
    loaded
}

pub(super) unsafe fn add_recent(
    raw: *mut c_void,
    leaves: &'static abi::XpEpubLeaves,
    resources: &app_abi::Resources,
) {
    #[cfg(feature = "app-test")]
    let raw = match unsafe { &*raw.cast::<Loaded>() } {
        Loaded::Reader(book) => book.as_ptr(),
        Loaded::Legacy {
            handle, services, ..
        } => return unsafe { (services.recents_add)(handle.as_ptr()) },
    };
    let mut value = unsafe { queries::book_view(raw) };
    let cache = unsafe { queries::cache_bytes(raw) };
    const CACHE_MAX: usize = CACHE_ROOT.len() + xp_core::book::cache_key::IDENTIFIED_MAX;
    const SUFFIX: &[u8] = b"/thumb_[HEIGHT].bmp";
    let mut cover = [0; CACHE_MAX + SUFFIX.len() + 1];
    if cache.len() <= CACHE_MAX {
        let length = cache.len() + SUFFIX.len();
        cover[..cache.len()].copy_from_slice(cache);
        cover[cache.len()..length].copy_from_slice(SUFFIX);
        value.cover = app_abi::Text::from_bytes(&cover[..length]);
    }
    unsafe { super::stores::add(leaves, resources, &value) };
}

pub(super) unsafe fn reader_pointer(raw: NonNull<c_void>) -> Option<NonNull<c_void>> {
    #[cfg(feature = "app-test")]
    return match unsafe { &*raw.cast::<Loaded>().as_ptr() } {
        Loaded::Reader(book) => Some(*book),
        Loaded::Legacy { .. } => None,
    };
    #[cfg(not(feature = "app-test"))]
    Some(raw)
}

#[cfg(feature = "app-test")]
pub(super) unsafe fn assert_real(raw: NonNull<c_void>) {
    assert!(matches!(
        unsafe { &*raw.cast::<Loaded>().as_ptr() },
        Loaded::Reader(_)
    ));
}

pub(super) unsafe fn set_extractor(book: Option<NonNull<c_void>>) {
    let raw = book.and_then(|book| reader_pointer(book));
    assert!(book.is_none() || raw.is_some());
    queries::bind_images(raw.map_or(core::ptr::null_mut(), NonNull::as_ptr));
}
