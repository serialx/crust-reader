//! The reader has closed and the shared sleep network has joined. All cache,
//! chapter and metadata loans end before the native upload acquires its lock.
use super::{progress_mapping, rich_position, Metadata, Position, ReaderBook, Rich, Span};
use crate::app::{
    clippings_facade::transfer::{xp_sync_clippings, Transport},
    epub::{session_book, PendingSleep, Text},
    exchange, App,
};
use core::{ffi::c_void, mem::MaybeUninit, ptr};

type Ptr = *mut c_void;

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
    stage: unsafe extern "C" fn(bool),
    options: unsafe extern "C" fn(*mut Snapshot),
    write: unsafe extern "C" fn(Span, f32, *const Rich, *const Span, Span, Span),
    extended: unsafe extern "C" fn(*const Metadata),
    sidecar: unsafe extern "C" fn(*const core::ffi::c_char, usize),
    failed: unsafe extern "C" fn(),
    filename: unsafe extern "C" fn() -> bool,
    document: unsafe extern "C" fn(Ptr, Span, *mut exchange::Loan) -> Ptr,
    clippings: unsafe extern "C" fn() -> bool,
    clip_open: unsafe extern "C" fn(Ptr, *const c_void) -> *const Transport,
    clip_close: unsafe extern "C" fn(Ptr),
}

unsafe extern "C" {
    static XP_SLEEP_SYNC: SleepSync;
}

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
        unsafe { (XP_SLEEP_SYNC.stage)(pending.is_some()) };
        crate::app::app()
            .expect("active reader")
            .sleep_sync
            .replace(pending);
    }

    pub(in crate::app::epub) fn moved(pending: &mut Option<Self>, from: &[u8], to: &[u8]) {
        if let Some(book) = pending {
            if book.path.bytes() == from && book.path.assign(to).is_err() {
                *pending = None;
                unsafe { (XP_SLEEP_SYNC.stage)(false) };
            }
        }
    }

    #[cfg(not(feature = "app-test"))]
    #[inline(never)]
    pub(in crate::app) unsafe fn send(self, leaves: &super::XpEpubLeaves, slot: Ptr) {
        self.upload(slot, |path, filename| {
            crate::app::epub::book_owner::document::hash(leaves, path, true, filename)
        });
    }

    // The digest is copied into the native document before its clipping loan.
    unsafe fn upload<T: AsRef<[u8]>>(
        &self,
        slot: Ptr,
        hash: impl FnOnce(&Text, bool) -> Option<T>,
    ) {
        if exchange::sleep_account().as_deref() != Some(self.account.as_slice()) {
            return;
        }
        let sync = &XP_SLEEP_SYNC;
        let Some(hash) = hash(&self.path, (sync.filename)()) else {
            return;
        };
        let mut get = exchange::Loan {
            path: Span::new(self.path.bytes()),
            hash: Span::new(&[]),
            document: ptr::null(),
            record: ptr::null_mut(),
        };
        let local = (sync.document)(slot, Span::new(hash.as_ref()), &mut get);
        let clipped = !(sync.clippings)() || sync.clip(&self.path, get.document);
        exchange::upload(&get, &self.account, local, clipped);
    }
}

impl SleepSync {
    #[inline(never)]
    unsafe fn clip(&self, path: &Text, document: *const c_void) -> bool {
        if !exchange::has_credentials() {
            return false;
        }
        let mut storage = MaybeUninit::<[usize; 32]>::uninit();
        let slot = storage.as_mut_ptr().cast();
        let transport = (self.clip_open)(slot, document);
        let ok = xp_sync_clippings(path.wire(), slot, &*transport);
        (self.clip_close)(slot);
        ok
    }

    #[inline(never)]
    fn prepare(&self, app: &App, pending: &PendingSleep) -> Option<()> {
        let mut snapshot = Snapshot {
            path: Span::new(pending.path.bytes()),
            local: pending.local,
            rich: false,
            metadata: false,
            extended: false,
        };
        unsafe { (self.options)(&mut snapshot) };
        let mut path = Text::copy(pending.path.bytes()).ok()?;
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
        let _lock = self.render_lock();
        let sync = unsafe { &XP_SLEEP_SYNC };
        let _loan = sync.lend_framebuffer.then(|| {
            FramebufferLoan::new(self.epub.framebuffer_lend, self.epub.framebuffer_restore)
        });
        let mut pending = self.sleep_sync.borrow_mut();
        if let Some(book) = pending.as_ref() {
            if sync.prepare(self, book).is_none() {
                *pending = None;
                unsafe { (sync.failed)() };
            }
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

// The host supplies the network and digest doubles around the same snapshot,
// account checks and upload as firmware.
#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_sync_upload(
    path: Span,
    moved: Span,
    start: unsafe extern "C" fn(Ptr) -> bool,
    digest: unsafe extern "C" fn(Span, bool) -> Span,
    release: unsafe extern "C" fn(Ptr),
) {
    let path = progress_mapping::span(path);
    let mut pending = PendingSleep::new(path, Position::default(), 1);
    (XP_SLEEP_SYNC.stage)(pending.is_some());
    if moved.len > 0 {
        PendingSleep::moved(&mut pending, path, progress_mapping::span(moved));
    }
    let mut storage = MaybeUninit::<[u64; 92]>::uninit();
    let slot = storage.as_mut_ptr().cast();
    if start(slot) {
        let book = pending.take().unwrap();
        book.upload(slot, |path, filename| {
            let hash = digest(Span::new(path.bytes()), filename);
            (hash.len != 0).then(|| progress_mapping::span(hash))
        });
        drop(book);
        release(slot);
    }
}
