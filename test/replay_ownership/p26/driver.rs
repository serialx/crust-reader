//! The shipping attempt loop over a small reader. Only its physical calls are scripted.
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    marker::PhantomData,
    ptr::{self, NonNull},
    sync::atomic::{AtomicBool, Ordering},
};
use std::boxed::Box;

static COMMIT: AtomicBool = AtomicBool::new(true);

type Raw = *mut c_void;
extern "C" {
    fn p26_render(scene: *mut *const SceneView, paint: *mut *const Paint);
    fn p26_note(event: *const core::ffi::c_char);
    fn p26_capture(dialog: Raw) -> bool;
    fn p26_open() -> Raw;
}
fn note(event: &core::ffi::CStr) {
    unsafe { p26_note(event.as_ptr()) }
}
#[repr(C)]
struct SceneView([u8; 0]);
#[repr(C)]
struct Paint([u8; 0]);

enum LoadError {
    Source,
    Memory,
}
enum Query {
    AsyncRefresh,
    UsesBandPath,
}
enum Pending {
    None,
    Menu,
}
struct ActionLabels;
struct FrozenPage;
struct PageLoan(NonNull<FrozenPage>);
impl Drop for PageLoan {
    fn drop(&mut self) {
        note(c"page-");
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}
struct ResourceAccess<'a>(PhantomData<&'a ()>);
struct Leaves {
    popup_active: unsafe fn(Raw) -> u8,
}
impl Leaves {
    fn query(&self, query: Query) -> u8 {
        u8::from(matches!(query, Query::UsesBandPath))
    }
    fn font_release(&self, _: u8) {
        note(c"release-fonts");
    }
}
struct Resources {
    font_owner: u8,
}
#[derive(Default)]
struct Damage([u8; 1]);
impl Damage {
    fn screen(&mut self, _: u8) -> &mut u8 {
        &mut self.0[0]
    }
}
struct Saved;
impl Saved {
    fn staged_bytes(&self) -> usize {
        0
    }
}
#[derive(Default)]
pub struct Toolbar {
    refuse: Cell<u32>,
    damage: UnsafeCell<Damage>,
}
impl Toolbar {
    fn stage_replacement(&self) -> Option<Saved> {
        note(c"stage");
        let bits = self.refuse.get();
        self.refuse.set(bits >> 1);
        (bits & 1 == 0).then_some(Saved)
    }
    fn restore_replacement(&self, _: Saved) {
        note(c"restore");
    }
}
struct State {
    overlay: u8,
    page_stored: bool,
    toolbar_retry: Pending,
}
struct History;
impl History {
    fn overlay_backing(&self) -> bool {
        true
    }
    fn receipt(&self) -> Option<()> {
        Some(())
    }
    fn set_overlay_backing(&self, value: bool) {
        note(if value { c"backing+" } else { c"backing-" });
    }
}
struct EpubSession {
    previous: bool,
    pages: Cell<u32>,
    popup: bool,
    toolbar: Toolbar,
    leaves: Leaves,
    resources: Resources,
    state: UnsafeCell<State>,
}
impl EpubSession {
    fn model<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(unsafe { &mut *self.state.get() })
    }
    fn page_resources(&self, _: &ResourceAccess<'_>) -> History {
        History
    }
    fn request_update(&self) {
        note(c"request-update");
    }
    fn overlay_popup(&self, _: &ResourceAccess<'_>) -> Option<NonNull<c_void>> {
        self.popup
            .then(|| NonNull::new(unsafe { p26_open() }).unwrap())
    }
    fn toolbar_underlay_labels(&self, _: &ResourceAccess<'_>) -> Option<ActionLabels> {
        None
    }
    unsafe fn borrow_toolbar_page(&self, _: Option<u8>) -> Option<PageLoan> {
        note(c"borrow-page");
        None
    }
    unsafe fn toolbar_page(&self, _: &ResourceAccess<'_>) -> Result<Box<FrozenPage>, LoadError> {
        let bits = self.pages.get();
        self.pages.set(bits >> 2);
        note(c"load-page");
        match bits & 3 {
            1 => Err(LoadError::Source),
            2 => Err(LoadError::Memory),
            _ => Ok(Box::new(FrozenPage)),
        }
    }
    fn toolbar(&self, _: &ResourceAccess<'_>) -> Option<children::ToolbarTarget> {
        Some(children::ToolbarTarget::Owned(NonNull::from(&self.toolbar)))
    }
    unsafe fn render_overlay_to(
        &self,
        _: &ResourceAccess<'_>,
        paint: &mut dyn FnMut(&SceneView, &Paint) -> bool,
    ) {
        note(c"\n   render");
        let (mut scene, mut bindings) = (ptr::null(), ptr::null());
        p26_render(&mut scene, &mut bindings);
        paint(&*scene, &*bindings);
    }
    fn push_overlay_refresh(&self, _: &ResourceAccess<'_>) {
        note(c"refresh");
    }
    fn settle_overlay_refresh(&self, _: &ResourceAccess<'_>) {
        note(c"settle");
    }
}
struct Request<'a> {
    reader: &'a EpubSession,
    page: *mut FrozenPage,
    popup: Raw,
    labels: Option<&'a ActionLabels>,
    deferred: bool,
    staged: usize,
    history: *mut u8,
}
struct Frame(PageLoan);
impl Frame {
    unsafe fn prepare(request: &Request<'_>, _: &SceneView, _: &Paint) -> Option<Self> {
        let Request {
            reader,
            deferred,
            staged,
            labels,
            history,
            ..
        } = request;
        assert!(!deferred && *staged == 0 && labels.is_none() && !history.is_null());
        assert_eq!(reader.popup, !request.popup.is_null());
        p26_capture(request.popup)
            .then(|| Self(PageLoan(NonNull::new(request.page).expect("a page to show"))))
    }
    // The upload owns the page from here on.
    unsafe fn release(self, _: *const Previous) -> bool {
        drop(self.0);
        COMMIT.load(Ordering::Relaxed)
    }
}
struct Previous;
unsafe fn previous_receipt(reader: &EpubSession) -> *const Previous {
    if reader.previous {
        &Previous
    } else {
        ptr::null()
    }
}
mod children {
    pub enum ToolbarTarget {
        Owned(core::ptr::NonNull<super::Toolbar>),
        #[allow(dead_code)]
        Closed,
    }
}
mod shipping {
    use super::*;
    include!("driver.inc");
}

/// Two bits of `pages` and one bit of `stages` script each attempt.
#[no_mangle]
unsafe extern "C" fn p26_driver(
    opening: bool,
    page: bool,
    previous: bool,
    pages: u32,
    commit: bool,
    popup: bool,
    stages: u32,
) {
    COMMIT.store(commit, Ordering::Relaxed);
    let session = EpubSession {
        previous,
        pages: Cell::new(pages),
        popup,
        toolbar: Toolbar {
            refuse: Cell::new(stages),
            ..Default::default()
        },
        leaves: Leaves {
            popup_active: |_| 1,
        },
        resources: Resources { font_owner: 0 },
        state: UnsafeCell::new(State {
            overlay: 1,
            page_stored: false,
            toolbar_retry: Pending::None,
        }),
    };
    let handled = session.prepare_toolbar(
        &ResourceAccess(PhantomData),
        opening,
        page.then(|| PageLoan(NonNull::from(Box::leak(Box::new(FrozenPage))))),
    );
    assert!(handled);
    session.model(|state| {
        note(match (&state.toolbar_retry, state.page_stored) {
            (Pending::Menu, _) => c"= pending",
            (_, true) => c"= shown",
            _ => c"= page first",
        })
    });
}
