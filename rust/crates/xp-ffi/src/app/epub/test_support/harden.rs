// SAFETY(unsafe_code): The fault fixture holds the test book and its cache for each synchronous query.
//! Host-only composition of the real load context and query/mapping owners.
use super::*;
use core::ptr;
use xp_core::sync::mapping::{self, Query};

type Fault = unsafe extern "C" fn();
unsafe extern "C" fn now() -> u32 {
    0
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_discover_parse(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cache: app_abi::Text,
    fault: Fault,
) -> u32 {
    let path = Text::copy(unsafe { path.bytes() }.unwrap()).unwrap();
    let cache_path = Text::copy(unsafe { cache.bytes() }.unwrap()).unwrap();
    let mut context = Context::new(&path, &cache_path, resources, leaves, now);
    let mut paths = Paths::default();
    // SAFETY: host supplies a synchronous injection hook.
    unsafe { fault() };
    let listed = css::discover(&context.items(), None, b"", &mut paths.css).unwrap_or(false);
    context.reset_metadata();
    context.parse_css(&paths, listed, Saved::Missing) as u32 | (u32::from(!listed) << 8)
}

struct NoChapterRead;
impl super::super::super::progress_mapping::Chapter for NoChapterRead {
    fn read(&self, _: &mut dyn FnMut(&[u8])) -> bool {
        panic!("zero-page save needs no chapter read")
    }
}
struct ProgressSource<'a>(&'a ReaderBook);
impl super::super::super::progress_mapping::Source for ProgressSource<'_> {
    type Chapter<'a>
        = NoChapterRead
    where
        Self: 'a;
    fn spine_count(&self) -> i32 {
        super::super::super::session_book::reader_spine_count(self.0)
    }
    fn chapter(&self, _: i32) -> Option<NoChapterRead> {
        Some(NoChapterRead)
    }
    fn query(&mut self, _: u32, _: i32, _: usize, _: &[u8]) -> i64 {
        panic!("unexpected save query")
    }
    #[allow(clippy::useless_conversion)]
    fn progress(&self, spine: i32, fraction: f32) -> Option<f32> {
        let raw = ptr::from_ref(self.0).cast_mut().cast();
        unsafe { queries::progress(raw, spine, fraction) }.into()
    }
    fn entity(_: &[u8]) -> i32 {
        panic!("unexpected entity")
    }
    fn log(&self, _: super::super::super::progress_mapping::Diagnostic<'_>) {}
    fn reverse(&mut self, _: i32, _: &mut dyn FnMut(&[u8])) -> bool {
        panic!("unexpected reverse")
    }
}

// The same seam compiles against the pre-fix numeric and checked-result APIs.
impl mapping::Mapping for ProgressSource<'_> {
    #[allow(clippy::useless_conversion)]
    fn q(&mut self, kind: Query, spine: i32, arg: usize, _: &[u8]) -> i64 {
        let raw = ptr::from_ref(self.0).cast_mut().cast();
        match kind {
            Query::BookSize => unsafe { queries::size(raw).into() },
            Query::SpineCount => unsafe { queries::spine_count(raw).into() },
            Query::SpineForSize => unsafe { queries::spine_for_size(raw, arg as u32).into() },
            Query::CumulativeSize => {
                let value: Option<u32> = unsafe { queries::cumulative_size(raw, spine) }.into();
                value.map_or(-1, i64::from)
            }
            Query::CachedPages => 1,
            _ => panic!("unexpected mapping query"),
        }
    }
    fn read(&mut self, _: i32, _: &mut xp_core::sync::reverse::Reverse) -> bool {
        panic!("percentage mapping must not read chapter content")
    }
    fn diagnose(&mut self, _: &mapping::Position, _: mapping::Event, _: &[u8]) {}
}
#[no_mangle]
#[allow(clippy::useless_conversion)]
pub unsafe extern "C" fn xp_epub_test_harden_progress(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    cache: app_abi::Text,
    fault: Fault,
    kind: u8,
) -> i32 {
    let cache_path = Text::copy(unsafe { cache.bytes() }.unwrap()).unwrap();
    let mut path = Text::default();
    path.assign_parts(&[cache_path.bytes(), b"/book.bin"])
        .unwrap();
    let mut cache = BookCache::new(leaves);
    let mut metadata = Metadata::default();
    cache.load(&mut metadata, &path).unwrap();
    let mut book = ReaderBook {
        resources,
        now,
        path,
        cache_path,
        metadata,
        cache,
        css: None,
        protection: Protection::Plain,
    };
    let raw = ptr::addr_of_mut!(book).cast();
    unsafe { fault() };
    if kind == 2 {
        let position = mapping::Position {
            spine: 64,
            page: 0,
            pages: 2,
            ..Default::default()
        };
        return super::super::super::progress_mapping::save(&mut ProgressSource(&book), &position)
            .map_or(-1, |saved| (saved.percentage * 10000.0 + 0.5) as i32);
    }
    if kind == 0 {
        let value: Option<f32> = unsafe { queries::progress(raw, 64, 0.5) }.into();
        return value.map_or(-1, |value| (value * 10000.0 + 0.5) as i32);
    }
    mapping::map(&mut ProgressSource(&book), b"", 0.71, 0, 1, 0).spine
}

// Real shipping book/cache queries feed the native percentage boundary under a HAL fault.
#[cfg(not(feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_harden_boundary(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    runtime: &'static app_abi::Runtime,
    cache: app_abi::Text,
    fault: Fault,
    known: u8,
    out: *mut app_abi::Screenshot,
) -> i32 {
    let cache_path = Text::copy(unsafe { cache.bytes() }.unwrap()).unwrap();
    let mut path = Text::default();
    path.assign_parts(&[cache_path.bytes(), b"/book.bin"])
        .unwrap();
    let mut cache = BookCache::new(leaves);
    let mut metadata = Metadata::default();
    cache.load(&mut metadata, &path).unwrap();
    let mut book = ReaderBook {
        resources,
        now,
        path,
        cache_path,
        metadata,
        cache,
        css: None,
        protection: Protection::Plain,
    };
    let raw = ptr::addr_of_mut!(book).cast();

    book.metadata.title.extend_from_slice(b"Book");
    let owner = super::super::super::EpubSession::try_new(
        b"/book.epub",
        false,
        3,
        leaves,
        runtime,
        resources,
    )
    .unwrap();
    let access = owner.borrowed_resources();
    owner.set_book(&access, core::ptr::NonNull::new(raw));
    owner.model(|state| {
        state.current.spine = 32;
        state.current.page = 1;
        state.facts.section = Some(super::super::super::state::SectionFacts {
            pages: 2,
            estimated_pages: 2,
            building: false,
            partial: false,
        });
    });
    if known != 0 {
        owner.model(|state| {
            state.current.spine = 99;
            state.facts.section.as_mut().unwrap().partial = true;
        });
        assert_eq!(owner.screenshot_info().end_progress_percent, 99);
        owner.model(|state| state.facts.section.as_mut().unwrap().partial = false);
        assert_eq!(owner.screenshot_info().end_progress_percent, 100);
        owner.model(|state| state.current.spine = 100);
        assert_eq!(owner.screenshot_info().end_progress_percent, 100);
        owner.model(|state| state.current.spine = 32);
        let info = owner.screenshot_info();
        assert_eq!((info.progress_percent, info.end_progress_percent), (33, 33));
    }
    owner.model(|state| state.current.spine = 64);
    unsafe { fault() };
    assert_eq!(
        owner.book_percent_for(super::super::super::projection::ChapterPosition {
            page: 1,
            count: 2
        }),
        -1
    );
    let info = owner.screenshot_info();
    let exit = super::super::super::base::xp_epub_test_exit_percent(&owner);
    unsafe { out.write(info) };
    super::super::super::bookmarks::test_failed_commit(
        &owner,
        core::ptr::NonNull::new(raw).unwrap(),
    );
    owner.set_book(&access, None);
    exit
}
