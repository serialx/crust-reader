//! Opens a book: from its cache, or by indexing the EPUB or text file first.
use super::{
    css::{self, CssCache, Parsed, Saved},
    items::Items,
    log::{message, with_bytes},
    package::{
        diagnostics,
        document::{self, Paths},
        Kind,
    },
    txt,
    writer::Writer,
    *,
};

pub(in crate::app::epub) enum LoadError {
    Failed,
    OutOfMemory,
    Protection(OpenError),
}

impl From<TryReserveError> for LoadError {
    fn from(_: TryReserveError) -> Self {
        Self::OutOfMemory
    }
}

macro_rules! log {
    ($book:expr, $severity:expr, $($argument:tt)*) => {
        message($book.leaves, $severity, b"EBP", format_args!($($argument)*))
    };
}

impl Items<'_> {
    /// Writes the item to `output` in pieces of at most `chunk` bytes.
    pub(super) fn copy_to(&self, href: &[u8], chunk: usize, output: &mut super::FileSlot) -> bool {
        unsafe extern "C" fn write(raw: *mut c_void, bytes: *const u8, length: usize) -> u8 {
            // SAFETY: copy_to lends the slot exclusively until stream returns.
            let output = unsafe { &mut *raw.cast::<super::FileSlot>() };
            // SAFETY: the sink receives length readable bytes for this call.
            u8::from(unsafe { output.write(bytes, length) } == length)
        }
        // SAFETY: the synchronous stream cannot retain the borrowed file.
        unsafe {
            self.stream(
                href,
                chunk,
                false,
                write,
                core::ptr::from_mut(output).cast(),
            )
        }
    }
}

// This transaction is unpublished. Parser/native sinks cannot borrow a ReaderBook.
struct Context<'a> {
    path: &'a Text,
    cache_path: &'a Text,
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    now: unsafe extern "C" fn() -> u32,
    metadata: Metadata,
    cache: BookCache,
    css: Option<Box<crate::css::Css>>,
    protection: Protection,
    consumer: cache::Consumer,
}

impl ReaderBook {
    // The caller constructs cache_path with the pinned native hash convention.
    // The source path moves only after successful load and checked owner allocation.
    pub(in crate::app::epub) fn load(
        path: &mut Text,
        cache_path: Text,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
        build_if_missing: bool,
        skip_css: bool,
    ) -> Result<Box<Self>, LoadError> {
        Self::load_for(
            path,
            cache_path,
            resources,
            leaves,
            now,
            build_if_missing,
            skip_css,
            cache::Consumer::Reader,
        )
    }

    pub(super) fn load_for(
        path: &mut Text,
        cache_path: Text,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
        build_if_missing: bool,
        skip_css: bool,
        consumer: cache::Consumer,
    ) -> Result<Box<Self>, LoadError> {
        let (metadata, cache, css, protection) = {
            let mut context = Context::new(path, &cache_path, resources, leaves, now);
            context.consumer = consumer;
            context.run(build_if_missing, skip_css)?;
            (
                context.metadata,
                context.cache,
                context.css,
                context.protection,
            )
        };
        let mut book = crate::css::boxed(Self {
            #[cfg(all(feature = "vector-fonts", not(feature = "app-test")))]
            publisher_paths: Vec::new(),
            resources,
            now,
            path: Text::default(),
            cache_path,
            metadata,
            cache,
            css,
            protection,
        })
        .ok_or(LoadError::OutOfMemory)?;
        book.path = core::mem::take(path);
        Ok(book)
    }
}

// A library scan never opens protection, builds caches or publishes a ReaderBook.
#[inline(never)]
pub(in crate::app) fn library_metadata(
    path: &Text,
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    now: unsafe extern "C" fn() -> u32,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let cache = super::super::session_book::find_cache_path(path, leaves, resources)?;
    read_metadata(path, cache, resources, leaves, now)
}

#[inline(never)]
pub(super) fn read_metadata(
    path: &Text,
    mut cache_path: Text,
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    now: unsafe extern "C" fn() -> u32,
) -> Option<(Vec<u8>, Vec<u8>)> {
    cache_path.append(b"/book.bin").ok()?;
    let mut metadata = Metadata::default();
    let cached =
        BookCache::new(leaves).load_for(&mut metadata, &cache_path, cache::Consumer::Library);
    drop(cache_path);
    if cached.is_err() {
        // Release partial cache fields before opening the archive once for both documents.
        metadata = Metadata::default();
        let items = Items {
            path,
            protection: &Protection::Plain,
            resources,
            leaves,
            now,
        };
        let mut archive = zip::Archive::new(path, resources, leaves);
        if !archive.open()
            || !document::parse(
                &items,
                Some(&mut archive),
                Kind::Opf,
                true,
                &mut Paths::default(),
                &mut metadata,
                None,
                None,
            )
        {
            return None;
        }
    }
    Some((metadata.title, metadata.author))
}

// A cache miss still leaves any opened protection available to the source converter.
#[derive(Default)]
pub(in crate::app) struct HomeCover {
    pub(super) href: Option<Vec<u8>>,
    pub(super) protection: Option<ProtectionLoan>,
}

impl HomeCover {
    pub(in crate::app) fn load(
        path: &Text,
        cache_path: &Text,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
    ) -> Self {
        Self::load_cover(path, cache_path, resources, leaves, now, false).0
    }

    // Both cover callers use the native metadata scan. Sleep also builds a
    // missing cache and keeps book.bin open until the converter returns.
    #[inline(never)]
    fn load_cover(
        path: &Text,
        cache_path: &Text,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
        build_if_missing: bool,
    ) -> (Self, File) {
        let mut context = Context::new(path, cache_path, resources, leaves, now);
        context.consumer = cache::Consumer::Native;
        let loaded = context.run(build_if_missing, true).is_ok();
        let cover = Self {
            href: loaded.then_some(context.metadata.cover),
            protection: match context.protection {
                Protection::Plain => None,
                Protection::Encrypted(loan) => Some(loan),
            },
        };
        (cover, context.cache.file)
    }
}

#[repr(C)]
#[cfg(not(feature = "app-test"))]
pub(in crate::app) struct SleepCover {
    pub cropped: bool,
    pub original: bool,
    pub generated: bool,
}

#[cfg(not(feature = "app-test"))]
pub(super) unsafe fn sleep_book_load(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    now: unsafe extern "C" fn() -> u32,
    path: app_abi::Text,
    cache: app_abi::Text,
    epub: *mut c_void,
    output: &mut SleepCover,
) -> bool {
    let copy = |text: app_abi::Text| Text::copy(unsafe { text.bytes() }?).ok();
    let (Some(path), Some(cache)) = (copy(path), copy(cache)) else {
        return false;
    };
    let (mut cover, file) = HomeCover::load_cover(&path, &cache, resources, leaves, now, true);
    let loaded = cover.href.is_some();
    output.generated = loaded
        && unsafe { cover.generate(&path, resources, epub, 0, leaves, now, Some(output)) }
            == crate::app::home_books::ThumbnailResult::Saved;
    // Close protection exactly once, while book.bin is still open.
    drop(cover);
    drop(file);
    loaded
}

impl<'a> Context<'a> {
    fn new(
        path: &'a Text,
        cache_path: &'a Text,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
    ) -> Self {
        Self {
            path,
            cache_path,
            resources,
            leaves,
            now,
            metadata: Metadata::default(),
            cache: BookCache::new(leaves),
            css: None,
            protection: Protection::Plain,
            consumer: cache::Consumer::Reader,
        }
    }

    fn run(&mut self, build_if_missing: bool, skip_css: bool) -> Result<(), LoadError> {
        self.log_path(b"Loading ePub: ");
        self.open_protection()?;
        if self.load_metadata()? {
            self.open_cached(build_if_missing, skip_css)
        } else if !build_if_missing {
            Err(LoadError::Failed)
        } else if txt::is_text(self.path.bytes()) {
            self.build_text()
        } else {
            self.index(skip_css)
        }
    }

    fn open_protection(&mut self) -> Result<(), LoadError> {
        let opened = Protection::open(
            #[cfg(not(feature = "app-test"))]
            self.resources,
            self.leaves,
            self.path,
        );
        match opened {
            Ok(protection) => {
                if matches!(protection, Protection::Encrypted(_)) {
                    log!(self, 0, "protected content; on-read access path open");
                }
                self.protection = protection;
                Ok(())
            }
            Err(error) => {
                if let OpenError::Message(reason) = &error {
                    let text = [b"protected content unavailable: ", reason.bytes()];
                    with_bytes(self.leaves, 1, b"EBP", &text, format_args!(""));
                }
                Err(LoadError::Protection(error))
            }
        }
    }

    fn open_cached(&mut self, build_if_missing: bool, skip_css: bool) -> Result<(), LoadError> {
        if txt::is_text(self.path.bytes()) {
            if self.text_is_current() {
                self.log_path(b"Loaded TXT/MD from cache: ");
                return Ok(());
            }
            self.log_path(b"TXT/MD cache invalid or outdated: ");
            if !build_if_missing {
                return Err(LoadError::Failed);
            }
            self.reset_metadata();
            return self.build_text();
        }
        if !skip_css {
            self.refresh_css()?;
        }
        self.css = None;
        self.log_path(b"Loaded ePub: ");
        Ok(())
    }

    /// Loads the saved rules, or parses the stylesheets again when they are missing or partial.
    fn refresh_css(&mut self) -> Result<(), LoadError> {
        let cache = self.css_cache();
        let saved = cache.inspect();
        if saved == Saved::Complete {
            match cache.load(&mut self.css) {
                Ok(()) => return Ok(()),
                Err(css::LoadError::Invalid) => {}
                Err(css::LoadError::LowMemory) => {
                    log!(
                        self,
                        1,
                        "Insufficient heap to load CSS cache; keeping it for a later retry"
                    );
                    return Ok(());
                }
            }
        }
        log!(
            self,
            0,
            "CSS cache missing, partial, or invalid; attempting to parse source stylesheets"
        );
        if matches!(saved, Saved::Complete | Saved::Invalid) {
            cache.delete();
        }
        // The parser fills a copy, so that a failed run leaves the cached fields alone.
        let mut work = self.metadata.try_clone()?;
        let mut paths = Paths::default();
        let mut listed = true;
        let mut parsed = Parsed::Failed;
        if self.parse(Kind::Opf, None, &mut paths, &mut work, None) {
            listed = css::discover(&self.items(), None, paths.base.bytes(), &mut paths.css)?;
            self.reset_metadata();
            parsed = self.parse_css(&paths, listed, saved);
        } else {
            log!(
                self,
                1,
                "Could not parse content.opf from cached bookMetadata for CSS files"
            );
        }
        self.reset_metadata();
        let loaded = self.load_metadata()?;
        self.require(loaded, b"Failed to reload cache after CSS rebuild")?;
        if parsed == Parsed::Complete || (parsed == Parsed::Partial && saved != Saved::Partial) {
            self.remove_sections()?;
        }
        listed.then_some(()).ok_or(LoadError::Failed)
    }

    /// Writes the spine and table of contents cache of a new EPUB, then opens it.
    fn index(&mut self, skip_css: bool) -> Result<(), LoadError> {
        let diagnostics = diagnostics::services(self.leaves);
        log!(self, 0, "Cache not found, building spine/TOC cache");
        if !self.resources.exists(self.cache_path) {
            self.leaves.make_directory(self.cache_path);
        }
        let start = self.millis();
        let mut paths = Paths::default();
        let mut work = Metadata::default();
        let mut writer = Writer::new(self.path, self.cache_path, self.resources, self.leaves);

        let pass = self.millis();
        let begun = writer.begin_opf().is_ok();
        self.require(begun, b"Could not begin writing content.opf pass")?;
        let mut archive = self.shared_archive();
        let sink = Some(&mut writer);
        let parsed = self.parse(Kind::Opf, archive.as_mut(), &mut paths, &mut work, sink);
        self.require(parsed, b"Could not parse content.opf")?;
        let base = paths.base.bytes();
        let listed = css::discover(&self.items(), archive.as_mut(), base, &mut paths.css)?;
        let ended = writer.end_opf().is_ok();
        self.require(ended, b"Could not end writing content.opf pass")?;
        log!(self, 0, "OPF pass completed in {} ms", self.since(pass));

        let pass = self.millis();
        let begun = writer.begin_toc(&diagnostics).is_ok();
        self.require(begun, b"Could not begin writing toc pass")?;
        let mut parsed = false;
        if !paths.nav.is_empty() {
            log!(self, 0, "Attempting to parse EPUB 3 nav document");
            let sink = Some(&mut writer);
            parsed = self.parse(Kind::Nav, archive.as_mut(), &mut paths, &mut work, sink);
        }
        if !parsed && !paths.ncx.is_empty() {
            log!(self, 0, "Falling back to NCX TOC");
            let sink = Some(&mut writer);
            parsed = self.parse(Kind::Ncx, archive.as_mut(), &mut paths, &mut work, sink);
        }
        if !parsed {
            log!(self, 1, "Warning: Could not parse any TOC format");
        }
        let ended = writer.end_toc().is_ok();
        self.require(ended, b"Could not end writing toc pass")?;
        log!(self, 0, "TOC pass completed in {} ms", self.since(pass));
        drop(archive);
        self.require(writer.end(), b"Could not end writing cache")?;

        let pass = self.millis();
        let built = writer.build(&work, &diagnostics).is_ok();
        self.require(built, b"Could not update mappings and sizes")?;
        log!(self, 0, "buildBookBin completed in {} ms", self.since(pass));
        log!(
            self,
            0,
            "Total indexing completed in {} ms",
            self.since(start)
        );
        if txt::cleanup(self.cache_path, self.resources, self.leaves).is_err() {
            log!(self, 0, "Could not cleanup tmp files - ignoring");
            return Err(LoadError::OutOfMemory);
        }
        drop(writer);
        self.reset_metadata();
        if !skip_css {
            let saved = self.css_cache().inspect();
            if self.parse_css(&paths, listed, saved) != Parsed::Failed {
                self.remove_sections()?;
            }
        }
        let loaded = self.load_metadata()?;
        self.require(loaded, b"Failed to reload cache after writing")?;
        self.log_path(b"Loaded ePub: ");
        listed.then_some(()).ok_or(LoadError::Failed)
    }

    fn build_text(&mut self) -> Result<(), LoadError> {
        let built = txt::build(
            self.path,
            self.cache_path,
            &mut self.cache,
            &mut self.metadata,
            self.consumer,
            self.resources,
            self.leaves,
            &diagnostics::services(self.leaves),
        );
        built.then_some(()).ok_or(LoadError::Failed)
    }

    fn text_is_current(&self) -> bool {
        self.cache.cumulative(0).is_some_and(|size| {
            txt::validate(
                self.path,
                self.cache_path,
                size,
                self.resources,
                self.leaves,
            )
        })
    }

    /// Sleep opens the ZIP separately for each size and stream request.
    /// Only the reader keeps an archive across the indexing passes.
    fn shared_archive(&self) -> Option<zip::Archive<'a>> {
        if self.consumer != cache::Consumer::Reader || !matches!(self.protection, Protection::Plain)
        {
            return None;
        }
        let mut archive = zip::Archive::new(self.path, self.resources, self.leaves);
        archive.open().then_some(archive)
    }

    fn parse(
        &self,
        kind: Kind,
        archive: Option<&mut zip::Archive<'a>>,
        paths: &mut Paths,
        metadata: &mut Metadata,
        writer: Option<&mut Writer<'a>>,
    ) -> bool {
        document::parse(
            &self.items(),
            archive,
            kind,
            false,
            paths,
            metadata,
            writer,
            None,
        )
    }

    // An incomplete list of stylesheets must not replace the saved rules.
    fn parse_css(&self, paths: &Paths, listed: bool, saved: Saved) -> Parsed {
        if !listed {
            return Parsed::Failed;
        }
        let keep_partial = saved == Saved::Partial;
        css::parse_files(&self.items(), &paths.css, self.css_cache(), keep_partial)
    }

    fn reset_metadata(&mut self) {
        self.metadata = Metadata::default();
        self.cache = BookCache::new(self.leaves);
    }

    fn load_metadata(&mut self) -> Result<bool, LoadError> {
        let mut path = Text::default();
        path.assign_parts(&[self.cache_path.bytes(), b"/book.bin"])?;
        let loaded = self
            .cache
            .load_for(&mut self.metadata, &path, self.consumer);
        Ok(loaded.is_ok())
    }

    fn remove_sections(&self) -> Result<(), LoadError> {
        let mut path = Text::default();
        path.assign_parts(&[self.cache_path.bytes(), b"/sections"])?;
        self.leaves.remove_tree(&path);
        Ok(())
    }

    fn items(&self) -> Items<'_> {
        Items {
            path: self.path,
            protection: &self.protection,
            resources: self.resources,
            leaves: self.leaves,
            now: self.now,
        }
    }

    fn css_cache(&self) -> CssCache<'a> {
        CssCache {
            directory: self.cache_path,
            resources: self.resources,
            leaves: self.leaves,
        }
    }

    fn millis(&self) -> u32 {
        // SAFETY: the platform clock is valid throughout book loading.
        unsafe { (self.now)() }
    }

    fn since(&self, start: u32) -> u32 {
        self.millis().wrapping_sub(start)
    }

    fn require(&self, done: bool, failure: &[u8]) -> Result<(), LoadError> {
        if done {
            return Ok(());
        }
        with_bytes(self.leaves, 1, b"EBP", &[failure], format_args!(""));
        Err(LoadError::Failed)
    }

    fn log_path(&self, prefix: &[u8]) {
        let path = self.path.bytes().split(|&byte| byte == 0).next();
        let text = [prefix, path.unwrap_or_default()];
        with_bytes(self.leaves, 0, b"EBP", &text, format_args!(""));
    }
}

#[cfg(any(feature = "app-test", feature = "chapter-test"))]
#[path = "../test_support/harden.rs"]
mod harden_tests;

#[cfg(any(feature = "app-test", feature = "chapter-test"))]
#[path = "../test_support/harden_rows.rs"]
mod harden_row_tests;
