//! The reader has closed and the shared sleep network has joined. All cache,
//! chapter and metadata loans end before the native upload acquires its lock.
use super::{progress_mapping, rich_position, Position, ReaderBook, Span};
use crate::app::{
    clippings_facade::transfer,
    epub::{session_book, PendingSleep, Text},
    exchange,
    exchange::progress::{Local, Pull, Text as OwnedText},
    App,
};
use core::{ffi::c_void, ptr};

type Ptr = *mut c_void;

#[repr(C)]
struct Snapshot {
    path: Span,
    local: Position,
    rich: bool,
    metadata: bool,
    extended: bool,
}

#[cfg(feature = "app-test")]
#[path = "../../../../../../test/sync_extensions/sleep.rs"]
mod host;
unsafe extern "C" {
    safe fn xp_sleep_sync_stage(pending: bool);
    safe fn xp_sleep_sync_lend() -> bool;
    safe fn xp_sleep_sync_failed();
    safe fn xp_sleep_sync_filename() -> bool;
    safe fn xp_sleep_sync_clippings() -> bool;
    fn xp_sleep_sync_options(out: &mut Snapshot);
    safe fn xp_sleep_sync_local() -> Ptr;
    safe fn xp_sleep_sync_missing_metadata();
}

// The sleep task maps once, then enters Upload once. The render guard
// outlives the local strings, remote response and document.
const _: () = assert!(
    core::mem::size_of::<Local>() <= core::mem::size_of::<[usize; 80]>()
        && core::mem::align_of::<Local>() <= 8
);
impl PendingSleep {
    fn new(path: &[u8], mut local: Position, count: i32) -> Option<Self> {
        if count > 0 && local.spine >= count {
            local = Position {
                spine: count - 1,
                page: 1,
                pages: 2,
                resolved: 1,
                ..Position::default()
            };
        }
        Some(Self {
            path: Text::copy(path).ok()?,
            account: exchange::sleep_account()?,
            local,
        })
    }

    #[cfg(not(feature = "app-test"))]
    #[inline(never)]
    pub(in crate::app::epub) fn capture(path: &[u8], local: Position, count: i32) {
        let pending = Self::new(path, local, count);
        xp_sleep_sync_stage(pending.is_some());
        crate::app::app()
            .expect("active reader")
            .sleep_sync
            .replace(pending);
    }

    pub(in crate::app::epub) fn moved(pending: &mut Option<Self>, from: &[u8], to: &[u8]) {
        if let Some(book) = pending {
            if book.path.bytes() == from && book.path.assign(to).is_err() {
                *pending = None;
                xp_sleep_sync_stage(false);
            }
        }
    }

    #[cfg(not(feature = "app-test"))]
    #[inline(never)]
    pub(in crate::app) unsafe fn send(self, leaves: &super::XpEpubLeaves) {
        self.upload(|path, filename| {
            crate::app::epub::book_owner::document::hash(leaves, path, true, filename)
        });
    }

    // Hold the copied digest until after the pull result is released.
    #[inline(never)]
    unsafe fn upload<T: AsRef<[u8]>>(self, hash: impl FnOnce(&Text, bool) -> Option<T>) {
        let local = xp_sleep_sync_local().cast::<Local>();
        {
            let mut document = OwnedText::default();
            let mut remote = Pull::default();
            if exchange::sleep_account().as_deref() == Some(self.account.as_slice()) {
                if let Some(hash) = hash(&self.path, xp_sleep_sync_filename()) {
                    document.copy(hash.as_ref(), true);
                    let clipped = !xp_sleep_sync_clippings()
                        || (exchange::has_credentials()
                            && transfer::sync(self.path.wire(), document.bytes()));
                    // SAFETY: successful mapping initialized local in the fixed sleep slot.
                    exchange::upload(
                        self.path.bytes(),
                        document.bytes(),
                        &self.account,
                        &mut *local,
                        &mut remote,
                        clipped,
                    );
                }
            }
            drop(self);
        }
        // SAFETY: the one-shot Upload consumed the mapping. Release unlocks after this drop.
        ptr::drop_in_place(local);
    }

    #[inline(never)]
    #[cfg(not(any(test, feature = "app-test")))]
    fn prepare(&self, app: &App) -> Option<()> {
        let mut snapshot = Snapshot {
            path: Span::new(self.path.bytes()),
            local: self.local,
            rich: false,
            metadata: false,
            extended: false,
        };
        // SAFETY: options only initializes flags on this borrowed snapshot.
        unsafe { xp_sleep_sync_options(&mut snapshot) };
        let mut path = Text::copy(self.path.bytes()).ok()?;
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
        Self::map(&book, &snapshot)
    }

    fn map(
        book: &ReaderBook,
        snapshot: &Snapshot,
        #[cfg(feature = "app-test")] sink: &host::SleepSync,
    ) -> Option<()> {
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
        let data = (
            saved.xpath.bytes(),
            saved.percentage,
            rich.as_ref(),
            filename.as_ref(),
            title,
            author,
        );
        #[cfg(feature = "app-test")]
        // SAFETY: the fixture copies all borrowed fields before returning.
        unsafe {
            host::mapped(book, snapshot, sink, data)
        };
        #[cfg(not(feature = "app-test"))]
        {
            // SAFETY: this private static slot is empty until the sleep task finishes mapping.
            let output = unsafe {
                xp_sleep_sync_local()
                    .cast::<core::mem::MaybeUninit<Local>>()
                    .as_mut()?
            }
            .write(Local::default());
            let (xpath, percentage, position, filename, title, author) = data;
            output.write(xpath, percentage, position, true);
            if let Some(name) = filename {
                // SAFETY: the filename and book fields borrow the pending path and live cache.
                output.metadata(
                    [unsafe { progress_mapping::span(*name) }, title, author],
                    true,
                );
                if snapshot.extended
                    && book
                        .sync_metadata(|isbn, asin, series, index| {
                            output.extended([isbn, asin, series], index, true)
                        })
                        .is_err()
                {
                    xp_sleep_sync_missing_metadata();
                }
                // SAFETY: snapshot.path borrows self.path throughout map.
                output.sidecar(unsafe { progress_mapping::span(snapshot.path) }, true);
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
        let _lock = self.render_lock();
        let _loan = xp_sleep_sync_lend().then(|| {
            FramebufferLoan::new(self.epub.framebuffer_lend, self.epub.framebuffer_restore)
        });
        let mut pending = self.sleep_sync.borrow_mut();
        if let Some(book) = pending.as_ref() {
            if book.prepare(self).is_none() {
                *pending = None;
                xp_sleep_sync_failed();
            }
        }
    }
}
