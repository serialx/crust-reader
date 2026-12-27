//! Replay of the last completed EPUB page.
//!
//! The render lock protects the reader and this registry. A serial screenshot
//! releases its page after that lock, so the list of open operations also needs
//! the short critical section.
use super::{
    renderer::{bands::Mono, FrozenPage},
    replay::{retain, xp_epub_release_page, SavedPage},
};
use crate::{
    app::{
        self,
        epub::{band_geometry::BandGeometry, EpubSession},
        scene::list::{xp_native_source_forget, xp_native_splash_adopt, Operations, Rows, Use},
        stable_owner,
    },
    page_render::images::resident::history,
};
use alloc::boxed::Box;
use core::{
    alloc::Layout,
    cell::Cell,
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};

extern crate alloc;

type Raw = *mut c_void;
pub(in crate::app::epub) const ROWS: usize = 80;

// `images` comes first: page_render/images/resident/history.rs reads it at the same address.
#[repr(C)]
struct Registry {
    images: history::ReaderImages,
    first: Cell<*const OpenPage>,
    sleep: Cell<*mut FrozenPage>,
    sleeping: Cell<bool>,
}

/// One operation that shares its page while it is open.
#[repr(C)]
pub(in crate::app::epub) struct OpenPage {
    next: Cell<*const OpenPage>,
    page: Cell<*mut FrozenPage>,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Registry>() == 60 && size_of::<OpenPage>() == 8);
    assert!(core::mem::offset_of!(Registry, first) == 48);
    assert!(core::mem::offset_of!(Registry, sleep) == 52);
    assert!(core::mem::offset_of!(Registry, sleeping) == 56);
    // The same heap blocks as before the move to Rust.
    assert!(size_of::<PageRows>() == 16 && size_of::<Repeated>() == 16);
};

extern "C" {
    fn xp_native_reader_white(visit: Use, context: Raw, out: Raw) -> bool;
}

struct Critical(&'static app::abi::Runtime);
impl Critical {
    fn enter() -> Self {
        let runtime = app::app().unwrap().runtime;
        unsafe { (runtime.model_lock)() };
        Self(runtime)
    }
}
impl Drop for Critical {
    fn drop(&mut self) {
        unsafe { (self.0.model_unlock)() };
    }
}

unsafe fn registry<'a>() -> Option<&'a Registry> {
    history::REGISTRY
        .load(Ordering::Relaxed)
        .cast::<Registry>()
        .as_ref()
}

/// Admit this reader before its first resident page. False means no memory.
pub(super) unsafe fn ensure(reader: &EpubSession) -> bool {
    if registry().is_none() {
        let Some(new) = stable_owner::allocate(|out: *mut Registry| {
            out.write(Registry {
                images: history::ReaderImages::new(ptr::from_ref(reader).cast_mut().cast()),
                first: Cell::new(ptr::null()),
                sleep: Cell::new(ptr::null_mut()),
                sleeping: Cell::new(false),
            });
        }) else {
            return false;
        };
        history::REGISTRY.store(Box::into_raw(new).cast(), Ordering::Relaxed);
    }
    registry().is_some_and(|r| ptr::eq(r.images.reader.cast(), reader))
}

/// A replaced page keeps its open operations but can no longer be shared.
/// On exit the registry goes too, with the reference kept for sleep.
unsafe fn forget(reader: &EpubSession, exiting: bool) {
    let Some(registry) = registry() else {
        return;
    };
    if !ptr::eq(registry.images.reader.cast(), reader) {
        return;
    }
    {
        let _lock = Critical::enter();
        while let Some(item) = registry.first.get().as_ref() {
            registry.first.set(item.next.get());
            item.page.set(ptr::null_mut());
        }
        if exiting {
            history::REGISTRY.store(ptr::null_mut(), Ordering::Relaxed);
        }
    }
    if exiting {
        let owned = Box::from_raw(ptr::from_ref(registry).cast_mut());
        assert!(owned.images.values.is_null());
        if !owned.sleep.get().is_null() {
            xp_epub_release_page(owned.sleep.get());
        }
    }
}

/// The page on the panel changed. Publish the root that lends it.
pub(super) unsafe fn publish(reader: &EpubSession) {
    forget(reader, false);
    super::actions::publish(
        ptr::from_ref(reader).cast_mut().cast(),
        super::replay::xp_epub_reader_replay,
    );
}

pub(in crate::app::epub) unsafe fn close(reader: &EpubSession) {
    forget(reader, true);
    xp_native_source_forget(ptr::from_ref(reader).cast_mut().cast());
}

/// Take one reference to a page that another operation already prepared.
pub(in crate::app::epub) unsafe fn borrow(
    reader: Option<&EpubSession>,
) -> Option<NonNull<FrozenPage>> {
    let registry = registry()?;
    if reader.is_some_and(|r| !ptr::eq(registry.images.reader.cast(), r)) {
        return None;
    }
    let _lock = Critical::enter();
    let page = NonNull::new(registry.sleep.get()).or_else(|| {
        let first = registry.first.get().as_ref()?;
        NonNull::new(first.page.get())
    })?;
    retain(page.as_ref());
    Some(page)
}

/// The page that open operations of this reader share. The caller holds one of them.
pub(in crate::app::epub) unsafe fn shown<'a>(reader: &EpubSession) -> Option<&'a FrozenPage> {
    let registry = registry()?;
    if !ptr::eq(registry.images.reader.cast(), reader) {
        return None;
    }
    if let Some(page) = registry.sleep.get().as_ref() {
        return Some(page);
    }
    registry.first.get().as_ref()?.page.get().as_ref()
}

enum Capture {
    Page(PageRef),
    Mono(Box<Mono>),
}

struct PageRef(NonNull<FrozenPage>);
impl PageRef {
    #[inline(always)]
    unsafe fn acquire(
        reader: &EpubSession,
        repeat: bool,
        out: Raw,
        shared: &mut bool,
        lost: &mut bool,
    ) -> Option<Capture> {
        if let Some(page) = borrow(Some(reader)) {
            *shared = true;
            return Some(Capture::Page(Self(page)));
        }
        // With the render lock held and no shared page, discard prewarmed
        // SD glyphs before rebuilding the receipt. A presentation pin defers eviction.
        let sleep = repeat && registry().is_some_and(|r| r.sleeping.get());
        if sleep {
            crate::font_runtime::release(reader.resources.font_owner.get().cast(), 3);
        }
        let mono = sleep
            && crate::app::scene::shown_list::for_sleep(out)
            && BandGeometry::current().height == 528
            && reader.transparent_sleep();
        let mut bitmap = if mono {
            Some(Mono::reserve(reader.resources)?)
        } else {
            None
        };
        let page = reader.freeze_page(&reader.borrowed_resources(), lost, bitmap.as_deref_mut())?;
        Some(match bitmap {
            Some(blocks) => Capture::Mono(blocks),
            None => Capture::Page(Self(NonNull::from(Box::leak(page)))),
        })
    }

    // Sleep entry keeps the first page that any of its consumers prepares.
    unsafe fn remember_sleep(&self) {
        if let Some(registry) = registry() {
            registry.remember_sleep(self.0);
        }
    }
}
impl Registry {
    unsafe fn remember_sleep(&self, page: NonNull<FrozenPage>) {
        if self.sleeping.get() && self.sleep.get().is_null() {
            retain(page.as_ref());
            self.sleep.set(page.as_ptr());
        }
    }
}

/// Sleep entry starts under the render lock. Keep the page of a pending toolbar first.
#[no_mangle]
unsafe extern "C" fn xp_epub_sleep_begin() {
    let Some(registry) = registry() else {
        return;
    };
    registry.sleeping.set(true);
    if let Some(page) = crate::app::epub::toolbar_bands::pending::page() {
        registry.remember_sleep(page);
    }
}

/// Give up the page kept for sleep. The caller holds the render lock.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_epub_sleep_end() {
    if let Some(registry) = registry() {
        registry.sleeping.set(false);
        if let Some(page) = NonNull::new(registry.sleep.replace(ptr::null_mut())) {
            xp_epub_release_page(page.as_ptr());
        }
    }
}
impl Drop for PageRef {
    fn drop(&mut self) {
        unsafe { xp_epub_release_page(self.0.as_ptr()) };
    }
}

impl OpenPage {
    pub(in crate::app::epub) const fn new() -> Self {
        Self {
            next: Cell::new(ptr::null()),
            page: Cell::new(ptr::null_mut()),
        }
    }

    // The node must stay at this address until it drops.
    pub(in crate::app::epub) unsafe fn record(
        &self,
        reader: &EpubSession,
        page: NonNull<FrozenPage>,
    ) {
        let Some(registry) = registry() else {
            return;
        };
        if !ptr::eq(registry.images.reader.cast(), reader) {
            return;
        }
        let _lock = Critical::enter();
        self.next.set(registry.first.get());
        registry.first.set(self);
        self.page.set(page.as_ptr());
    }
}
impl Drop for OpenPage {
    fn drop(&mut self) {
        let _lock = Critical::enter();
        // A forgotten node has no page, and its registry may be gone.
        if self.page.get().is_null() {
            return;
        }
        unsafe {
            let mut link = &registry().unwrap().first;
            while !ptr::eq(link.get(), self) {
                link = &(*link.get()).next;
            }
            link.set(self.next.get());
        }
    }
}

pub(in crate::app::epub) struct Strip(NonNull<u8>);
impl Strip {
    fn layout() -> Layout {
        Layout::array::<u8>(BandGeometry::current().stride * ROWS).unwrap()
    }
    pub(in crate::app::epub) fn new() -> Option<Self> {
        NonNull::new(unsafe { alloc::alloc::alloc(Self::layout()) }).map(Self)
    }
    pub(in crate::app::epub) fn pixels(&self) -> *mut u8 {
        self.0.as_ptr()
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        unsafe { alloc::alloc::dealloc(self.0.as_ptr(), Self::layout()) };
    }
}

// Fields drop in this order: pixels, list node, then the page reference.
struct PageRows {
    strip: Option<Strip>,
    open: OpenPage,
    page: PageRef,
}
impl PageRows {
    unsafe fn new(page: PageRef) -> Option<Box<Self>> {
        stable_owner::allocate(|out: *mut Self| {
            out.write(Self {
                strip: None,
                open: OpenPage::new(),
                page,
            });
        })
    }
    fn prepare(&mut self) -> bool {
        if self.strip.is_none() {
            self.strip = Strip::new();
        }
        self.strip.is_some()
    }
    unsafe fn band(&self, first: i32, count: i32) -> *const u8 {
        let strip = self.strip.as_ref().unwrap().pixels();
        // The consumer was promised every row of a prepared page.
        assert!(self
            .page
            .0
            .as_ref()
            .paint(strip, first as u16, count as u16));
        strip
    }
}

/// Sleep either reopens the saved section or keeps just the mono bands.
/// Keep the original 16-byte owner for both recipes.
#[repr(u8)]
enum Repeated {
    Reader {
        pixels: Option<Box<PageRows>>,
        operands: Box<SavedPage>,
        orientation: u32,
    },
    Mono {
        blocks: Option<Box<Mono>>,
        message: bool,
    },
}
impl Repeated {
    unsafe fn prepare(&mut self) -> bool {
        match self {
            Self::Mono { blocks, .. } => blocks.is_some(),
            Self::Reader {
                pixels,
                operands,
                orientation,
            } => {
                if pixels.is_none() {
                    *pixels = Self::reopen(operands, *orientation as u8);
                }
                pixels.is_some()
            }
        }
    }
    unsafe fn reopen(operands: &SavedPage, orientation: u8) -> Option<Box<PageRows>> {
        // Take the small block before the page, in the order of the first capture.
        let storage = stable_owner::allocate(|_: *mut MaybeUninit<PageRows>| {})?;
        let page = operands.reopen_at(orientation)?;
        let mut rows = Box::write(
            storage,
            PageRows {
                strip: None,
                open: OpenPage::new(),
                page: PageRef(NonNull::from(Box::leak(page))),
            },
        );
        rows.prepare().then_some(rows)
    }
}

static ONCE: Operations = Operations {
    band: xp_epub_rows_band,
    release: xp_epub_rows_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: None,
    all_prepared: false,
};
// Another consumer holds the page, or its illustrations need the open book.
// Drop only the strip between two reads.
static SHARED: Operations = Operations {
    prepare: Some(xp_epub_rows_prepare),
    release_pixels: Some(xp_epub_rows_release_pixels),
    ..ONCE
};
static REPEATED: Operations = Operations {
    band: xp_epub_repeat_band,
    release: xp_epub_repeat_release,
    prepare: Some(xp_epub_repeat_prepare),
    release_pixels: Some(xp_epub_repeat_release_pixels),
    ..ONCE
};

/// Lend or detach the page without its action labels. The caller holds the
/// render lock and a live reader. Detached rows can outlive both.
#[no_mangle]
pub(super) unsafe extern "C" fn xp_epub_page_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let reader = &*owner.cast::<EpubSession>();
    let (mut shared, mut lost) = (false, false);
    let Some(page) = PageRef::acquire(reader, repeat, out, &mut shared, &mut lost) else {
        return lost && xp_native_reader_white(visit, context, out);
    };
    if let Capture::Page(page) = &page {
        page.remember_sleep();
    }
    if !out.is_null() {
        return detach(reader, page, shared, out, repeat);
    }
    let Capture::Page(page) = page else {
        return false;
    };
    let Some(visit) = visit else {
        return false;
    };
    let open = OpenPage::new();
    open.record(reader, page.0);
    let mut rows = Rows {
        owner: page.0.as_ptr().cast(),
        paint: xp_epub_page_paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    true
}

#[inline(never)]
unsafe fn detach(
    reader: &EpubSession,
    page: Capture,
    shared: bool,
    out: Raw,
    repeat: bool,
) -> bool {
    let page = match page {
        Capture::Page(page) => page,
        Capture::Mono(blocks) => {
            let Some(owner) = stable_owner::allocate(|out: *mut Repeated| {
                out.write(Repeated::Mono {
                    blocks: Some(blocks),
                    message: true,
                });
            }) else {
                return false;
            };
            xp_native_splash_adopt(out, Box::into_raw(owner).cast(), &REPEATED);
            return true;
        }
    };
    let Some(mut rows) = PageRows::new(page) else {
        return false;
    };
    rows.open.record(reader, rows.page.0);
    if !rows.prepare() {
        return false;
    }
    let mut operations = &ONCE;
    if repeat {
        if shared || registry().is_some_and(|r| r.images.count > 1) {
            operations = &SHARED;
        } else if let Some(storage) = stable_owner::allocate(|_: *mut MaybeUninit<Repeated>| {}) {
            if let Some(operands) = SavedPage::capture(reader) {
                let orientation = rows.page.0.as_ref().orientation().into();
                let saved = Box::write(
                    storage,
                    Repeated::Reader {
                        pixels: Some(rows),
                        operands,
                        orientation,
                    },
                );
                xp_native_splash_adopt(out, Box::into_raw(saved).cast(), &REPEATED);
                return true;
            }
        }
    }
    xp_native_splash_adopt(out, Box::into_raw(rows).cast(), operations);
    true
}

#[no_mangle]
unsafe extern "C" fn xp_epub_page_paint(page: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    (*page.cast::<FrozenPage>()).paint(out, first as u16, count as u16)
}

#[no_mangle]
unsafe extern "C" fn xp_epub_rows_band(rows: Raw, first: i32, count: i32) -> *const u8 {
    (*rows.cast::<PageRows>()).band(first, count)
}
#[no_mangle]
unsafe extern "C" fn xp_epub_rows_release(rows: Raw) {
    drop(Box::from_raw(rows.cast::<PageRows>()));
}
#[no_mangle]
unsafe extern "C" fn xp_epub_rows_prepare(rows: Raw) -> bool {
    (*rows.cast::<PageRows>()).prepare()
}
#[no_mangle]
unsafe extern "C" fn xp_epub_rows_release_pixels(rows: Raw) {
    (*rows.cast::<PageRows>()).strip = None;
}

#[no_mangle]
unsafe extern "C" fn xp_epub_repeat_band(saved: Raw, first: i32, count: i32) -> *const u8 {
    let saved = &*saved.cast::<Repeated>();
    match saved {
        Repeated::Mono {
            blocks: Some(bitmap),
            ..
        } => bitmap.band(first, count),
        Repeated::Reader {
            pixels: Some(rows), ..
        } => rows.band(first, count),
        _ => ptr::null(),
    }
}
#[no_mangle]
unsafe extern "C" fn xp_epub_repeat_release(saved: Raw) {
    drop(Box::from_raw(saved.cast::<Repeated>()));
}
#[no_mangle]
unsafe extern "C" fn xp_epub_repeat_prepare(saved: Raw) -> bool {
    (*saved.cast::<Repeated>()).prepare()
}
#[no_mangle]
unsafe extern "C" fn xp_epub_repeat_release_pixels(saved: Raw) {
    match &mut *saved.cast::<Repeated>() {
        Repeated::Reader { pixels, .. } => *pixels = None,
        // release_pixels_into ends the message. park ends the dense copy, before decoding.
        Repeated::Mono { message, blocks } => {
            if !*message {
                *blocks = None;
            }
            *message = false;
        }
    }
}
