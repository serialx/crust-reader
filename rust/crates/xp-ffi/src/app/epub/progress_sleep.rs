//! The reader has closed and the shared sleep network has joined. All cache,
//! chapter and metadata loans end before the native upload acquires its lock.
use super::{progress_mapping, rich_position, Metadata, Position, ReaderBook, Rich, Span};
use crate::app::{
    epub::{session_book, Text},
    App,
};
use core::{mem::MaybeUninit, ptr};

#[repr(C)]
struct Snapshot {
    path: Span,
    local: Position,
    rich: bool,
    metadata: bool,
    extended: bool,
}

#[repr(C)]
struct SleepSync {
    lend_framebuffer: bool,
    snapshot: unsafe extern "C" fn(*mut Snapshot) -> bool,
    write: unsafe extern "C" fn(Span, f32, *const Rich, *const Span, Span, Span),
    extended: unsafe extern "C" fn(*const Metadata),
    sidecar: unsafe extern "C" fn(*const core::ffi::c_char, usize),
    failed: unsafe extern "C" fn(),
}

impl SleepSync {
    #[inline(never)]
    fn prepare(&self, app: &App) -> Option<()> {
        let mut snapshot = MaybeUninit::uninit();
        if !unsafe { (self.snapshot)(snapshot.as_mut_ptr()) } {
            return Some(());
        }
        // The pending path survives until cancellation or the subsequent upload.
        let snapshot = unsafe { snapshot.assume_init() };
        let bytes = unsafe { progress_mapping::span(snapshot.path) };
        let mut path = Text::copy(bytes).ok()?;
        let cache = session_book::find_cache_path(&path, app.epub, app.resources)?;
        unsafe {
            if (app.resources.path_exists)(cache.wire()) == 0 {
                (app.epub.path_mkdir)(cache.wire());
            }
        }
        let book = ReaderBook::load_sync(
            &mut path,
            cache,
            app.resources,
            app.epub,
            app.runtime.now_ms,
        )?;
        self.map(&book, &snapshot)
    }

    fn map(&self, book: &ReaderBook, snapshot: &Snapshot) -> Option<()> {
        let local = &snapshot.local;
        let mut source = super::Native {
            owner: super::Owner::Sleep(book),
            ..book.sync_source()
        };
        let saved = progress_mapping::save(&mut source, local)?;
        let rich = snapshot.rich.then(|| {
            rich_position(
                saved.percentage,
                local.spine,
                local.page,
                local.pages,
                local.paragraph,
                local.has_paragraph,
            )
        });
        let filename = snapshot.metadata.then(|| {
            let path = unsafe { progress_mapping::span(snapshot.path) };
            Span::new(xp_core::sync::document::filename(path))
        });
        let (title, author) = book.sync_title_author();
        unsafe {
            (self.write)(
                Span::new(saved.xpath.bytes()),
                saved.percentage,
                rich.as_ref().map_or(ptr::null(), ptr::from_ref),
                filename.as_ref().map_or(ptr::null(), ptr::from_ref),
                Span::new(title),
                Span::new(author),
            );
        }
        if snapshot.metadata {
            if snapshot.extended {
                book.write_extended(|fields| unsafe { (self.extended)(fields) });
            }
            unsafe {
                crate::app::exchange::sidecar_path(snapshot.path, |path, cap| {
                    (self.sidecar)(path, cap)
                });
            }
        }
        Some(())
    }
}

#[cfg(not(any(test, feature = "app-test")))]
impl App {
    #[inline(never)]
    pub(in crate::app) fn prepare_sleep_sync(&self) {
        use super::FramebufferLoan;
        use xp_ui::app::Services;
        unsafe extern "C" {
            static XP_SLEEP_SYNC: SleepSync;
        }
        let _lock = self.render_lock();
        let sync = unsafe { &XP_SLEEP_SYNC };
        let _loan = sync.lend_framebuffer.then(|| {
            FramebufferLoan::new(self.epub.framebuffer_lend, self.epub.framebuffer_restore)
        });
        if sync.prepare(self).is_none() {
            unsafe { (sync.failed)() };
        }
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_sleep_map(
    book: &ReaderBook,
    sync: &SleepSync,
    snapshot: &Snapshot,
) -> bool {
    sync.map(book, snapshot).is_some()
}
