//! A toolbar update owns the reconstructed page and the frozen menu through its FAST upload.
extern crate alloc;
use super::{
    children::toolbar_view::Loan,
    option_popup::dialog,
    page_owner::LoadError,
    render,
    render_resources::{
        physical::{Physical, Query},
        renderer::FrozenPage,
        ActionLabels,
    },
    section_owner::ReaderSection,
    EpubSession, ResourceAccess,
};
use crate::{
    app::scene::list::{Replay, Use},
    ui_plan::Plan,
};
use core::{
    ffi::{c_void, CStr},
    ptr,
};
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::{Command, Kind},
};

mod direct;
mod list;
use direct::{recipe, xp_toolbar_replay, Device, Layers, Ptr};
use recipe::{Actions, Leaf, Receipt};

type Raw = *mut c_void;

// Wire layouts and operation order mirror RustEpubResources.cpp.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Prepare {
    Dialog,
    Open,
    Direct,
    List,
    Drop,
    Borrow,
    Capture,
}
/// Record the live dialog above the toolbar in `plan`.
#[repr(C)]
struct Dialog {
    plan: *mut Plan,
    popup: Raw,
    selection: i32,
}
#[repr(C)]
struct Open {
    /// Null for the direct toolbar.
    scene: *const SceneView,
    deferred: bool,
    frame: Raw,
    layers: *mut Layers,
}
#[repr(C)]
struct Direct {
    frame: Raw,
    owner: *const EpubSession,
    page: *mut FrozenPage,
    source: *const recipe::Source,
    history: Raw,
    popup: Raw,
}
#[repr(C)]
struct List {
    frame: Raw,
    owner: *const EpubSession,
    page: *mut FrozenPage,
    scene: *const SceneView,
    paint: *const Paint,
    popup: Raw,
    labels: *const ActionLabels,
    history: Raw,
    /// Null shows a toolbar that nothing can replay.
    receipt: *mut list::Receipt,
    replay: Replay,
}
#[repr(C)]
struct Borrow {
    source: *const c_void,
    visit: Use,
    context: Raw,
}

extern "C" {
    fn xp_native_toolbar_prepare(operation: Prepare, request: Raw) -> bool;
    fn xp_native_toolbar_release(frame: Raw, previous: *const recipe::Source) -> bool;
    fn xp_native_recorded_source() -> *const recipe::Source;
}
unsafe fn prepare<T>(operation: Prepare, request: &mut T) -> bool {
    xp_native_toolbar_prepare(operation, ptr::from_mut(request).cast())
}

/// Lend the rows of the toolbar whose baseline the panel still needs.
unsafe fn borrow_pending(source: *const c_void, visit: Use, context: Raw) -> bool {
    prepare(
        Prepare::Borrow,
        &mut Borrow {
            source,
            visit,
            context,
        },
    )
}

/// The direct receipt on the panel, if this reader published it.
unsafe fn previous_receipt(reader: &EpubSession) -> *const recipe::Source {
    let source = xp_native_recorded_source();
    let ours = source.as_ref().is_some_and(|s| {
        s.replay as usize == xp_toolbar_replay as Replay as usize
            && ptr::eq((*s.owner.get().cast::<Receipt>()).reader().cast(), reader)
    });
    if ours && reader.leaves.query(Query::DirectToolbar) != 0 {
        source
    } else {
        ptr::null()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Pending {
    #[default]
    None,
    Menu,
    Percent,
}

#[repr(C)]
struct PendingToolbarPage {
    reader: *const EpubSession,
    page: *const FrozenPage,
    orientation: u8,
}

struct PageLoan(ptr::NonNull<FrozenPage>);

impl Drop for PageLoan {
    fn drop(&mut self) {
        unsafe { super::render::xp_epub_release_page(self.0.as_ptr()) };
    }
}

impl EpubSession {
    unsafe fn borrow_toolbar_page(&self, orientation: Option<u8>) -> Option<PageLoan> {
        let held = PageLoan(super::render::pages::borrow(Some(self))?);
        if let Some(orientation) = orientation {
            let mut candidate = PendingToolbarPage {
                reader: self,
                page: held.0.as_ptr(),
                orientation,
            };
            if !super::render::xp_native_reader_source(ptr::from_mut(&mut candidate).cast(), 4) {
                return None;
            }
        }
        Some(held)
    }

    fn toolbar_underlay_labels(&self, access: &ResourceAccess<'_>) -> Option<ActionLabels> {
        let receipt = self.page_resources(access).receipt()?;
        (!receipt.messages[0].is_null()).then_some(ActionLabels {
            messages: receipt.messages,
            progress: receipt.progress,
        })
    }

    unsafe fn toolbar_page(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Result<super::Box<FrozenPage>, LoadError> {
        let section = self.section(access).ok_or(LoadError::Source)?;
        let receipt = self
            .page_resources(access)
            .receipt()
            .ok_or(LoadError::Source)?;
        let page =
            ReaderSection::load_page_result(section, self.model(|state| state.current.page))?;
        self.freeze_loaded_page(access, &page, &receipt, true)
            .ok_or(LoadError::Memory)
    }

    // A pending transition owns the next complete input gesture. The last uploaded
    // menu stays on the panel until its replacement can be prepared.
    pub(super) fn retry_pending_toolbar(&self) -> bool {
        let pending = self.model(|state| state.toolbar_retry);
        if pending == Pending::None {
            return false;
        }
        let mut input = core::mem::MaybeUninit::uninit();
        unsafe { self.leaves.input_snapshot(input.as_mut_ptr()) };
        let input = unsafe { input.assume_init() };
        if input.released & xp_ui::model::BACK != 0 {
            self.model(|state| state.toolbar_retry = Pending::None);
            return false;
        }
        if input.released != 0
            || input.touch_flags & xp_ui::model::TOUCH_RELEASED != 0
            || input.swipe != 0
        {
            self.model(|state| state.toolbar_retry = Pending::None);
            match pending {
                Pending::Menu => self.redraw_overlay(),
                Pending::Percent => self.activate_more_row(self.model(|state| state.panel_index)),
                Pending::None => {}
            }
        }
        true
    }

    pub(super) unsafe fn restore_toolbar_page(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Result<bool, LoadError> {
        if self.leaves.query(Query::UsesBandPath) == 0 {
            (self.leaves.render_restore_bw)(0);
            return Ok(true);
        }
        if self.borrow_toolbar_page(None).is_none() {
            let _page = self.toolbar_page(access).or_else(|_| {
                self.leaves.font_release(self.resources.font_owner);
                self.toolbar_page(access)
            })?;
        }
        self.page_resources(access).mark_restored_percent();
        Ok(true)
    }

    pub(super) unsafe fn replace_toolbar(
        &self,
        access: &ResourceAccess<'_>,
        opening: bool,
        after_settle: impl FnOnce(),
    ) -> bool {
        let history = self.page_resources(access);
        let loan = if !opening
            && history.overlay_backing()
            && self.with_recovery(|state, recovery| {
                state.refresh_pending
                    && !state.facts.frame_stale
                    && recovery.committed_position.is_some_and(|pos| {
                        pos.page == state.current.page && pos.spine == state.current.spine
                    })
            }) == Some(true)
        {
            history
                .receipt()
                .and_then(|r| self.borrow_toolbar_page(Some(r.display.orientation())))
        } else {
            None
        };
        self.settle_overlay_refresh(access);
        after_settle();
        self.prepare_toolbar(access, opening, loan)
    }

    pub(super) unsafe fn toolbar_from_page(
        &self,
        access: &ResourceAccess<'_>,
        opening: bool,
    ) -> bool {
        self.prepare_toolbar(access, opening, None)
    }

    #[inline(never)]
    unsafe fn prepare_toolbar(
        &self,
        access: &ResourceAccess<'_>,
        opening: bool,
        mut loan: Option<PageLoan>,
    ) -> bool {
        // No-shadow refresh reads the baseline again when the next stock operation settles it.
        let deferred = self.leaves.query(Query::AsyncRefresh) != 0;
        if self.leaves.query(Query::UsesBandPath) == 0 {
            return false;
        }
        let history = self.page_resources(access);
        if opening && !history.overlay_backing() && history.receipt().is_none() {
            // The page has not committed yet. Its ordinary render will reopen the menu.
            self.request_update();
            return true;
        }
        let popup = self
            .overlay_popup(access)
            .filter(|p| (self.leaves.popup_active)(p.as_ptr()) != 0);
        let labels = self.toolbar_underlay_labels(access);
        for attempt in 0..2 {
            if attempt != 0 {
                self.leaves.font_release(self.resources.font_owner);
            }
            let opened = if opening {
                self.borrow_toolbar_page(None)
            } else {
                None
            };
            let mut loaded = None;
            if loan.is_none() && opened.is_none() {
                match self.toolbar_page(access) {
                    Ok(page) => loaded = Some(PageLoan(ptr::NonNull::from(super::Box::leak(page)))),
                    Err(LoadError::Source) if attempt != 0 => {
                        history.set_overlay_backing(false);
                        self.model(|state| state.page_stored = false);
                        self.request_update();
                        return true;
                    }
                    Err(_) => continue,
                }
            }
            let page = loan
                .as_ref()
                .or(opened.as_ref())
                .or(loaded.as_ref())
                .expect("toolbar page prepared");
            let Some(super::children::ToolbarTarget::Owned(toolbar)) = self.toolbar(access) else {
                continue;
            };
            let receipt = previous_receipt(self);
            let previous = if receipt.is_null() {
                None
            } else {
                let Some(previous) = toolbar.as_ref().stage_replacement() else {
                    continue;
                };
                Some((toolbar, previous))
            };
            let screen = self.model(|state| state.overlay as u8) * 2 + u8::from(popup.is_some());
            let damage = (&mut *toolbar.as_ref().damage.get()).screen(screen);
            // Only a loan from the pending toolbar proves that its frozen page is unchanged.
            if loan.is_none() {
                *damage = Default::default();
            }
            let request = Request {
                reader: self,
                page: page.0.as_ptr(),
                popup: popup.map_or(ptr::null_mut(), |p| p.as_ptr()),
                labels: labels.as_ref(),
                deferred,
                staged: previous
                    .as_ref()
                    .map_or(0, |(_, frame)| frame.staged_bytes()),
                history: ptr::from_mut(damage).cast(),
            };
            let mut frame = None;
            self.render_overlay_to(access, &mut |view, paint| {
                frame = Frame::prepare(&request, view, paint);
                frame.is_some()
            });
            if let Some(frame) = frame {
                // A prepared toolbar owns the page through the deferred baseline upload.
                core::mem::forget(loan.take().or(opened).or(loaded));
                self.push_overlay_refresh(access);
                if frame.release(receipt) {
                    history.set_overlay_backing(true);
                    self.model(|state| state.page_stored = true);
                    return true;
                }
                self.settle_overlay_refresh(access);
                if let Some((toolbar, saved)) = previous {
                    toolbar.as_ref().restore_replacement(saved);
                }
                break;
            }
            if let Some((toolbar, saved)) = previous {
                toolbar.as_ref().restore_replacement(saved);
            }
        }
        self.model(|state| state.toolbar_retry = Pending::Menu);
        true
    }
}

/// The operands of one attempt. Refusal leaves the page with the caller.
struct Request<'a> {
    reader: &'a EpubSession,
    page: *mut FrozenPage,
    popup: Raw,
    labels: Option<&'a ActionLabels>,
    deferred: bool,
    /// The frame that keeps the previous receipt counts against the new plan.
    staged: usize,
    history: Raw,
}

/// One prepared toolbar on its way to the panel.
struct Frame(Raw);
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { xp_native_toolbar_prepare(Prepare::Drop, self.0) };
    }
}
/// The native frame owns the layers.
struct Staged(*mut Layers);
impl AsMut<Option<alloc::boxed::Box<Plan>>> for Staged {
    fn as_mut(&mut self) -> &mut Option<alloc::boxed::Box<Plan>> {
        unsafe { &mut (*self.0).overlay }
    }
}

impl Frame {
    /// The scene and its labels are borrowed for this call only.
    #[inline(never)]
    unsafe fn prepare(request: &Request<'_>, view: &SceneView, paint: &Paint) -> Option<Self> {
        let direct = request.reader.leaves.query(Query::DirectToolbar) != 0;
        let mut open = Open {
            scene: if direct { ptr::null() } else { view },
            deferred: request.deferred,
            frame: ptr::null_mut(),
            layers: ptr::null_mut(),
        };
        if !prepare(Prepare::Open, &mut open) {
            return None;
        }
        let frame = Self(open.frame);
        let ready = if direct {
            let source = record(request, view, paint, open.layers)?;
            prepare(
                Prepare::Direct,
                &mut Direct {
                    frame: frame.0,
                    owner: request.reader,
                    page: request.page,
                    source,
                    history: request.history,
                    popup: request.popup,
                },
            )
        } else {
            let loan = Loan::new(paint);
            let scene = list::Scene {
                commands: view.commands,
                count: view.command_count,
                end: loan.end().cast(),
            };
            let receipt =
                list::Receipt::save(scene, |h| loan.text(h), request.reader, request.popup);
            prepare(
                Prepare::List,
                &mut List {
                    frame: frame.0,
                    owner: request.reader,
                    page: request.page,
                    scene: view,
                    paint,
                    popup: request.popup,
                    labels: request.labels.map_or(ptr::null(), ptr::from_ref),
                    history: request.history,
                    receipt: receipt.unwrap_or(ptr::null_mut()),
                    replay: list::xp_toolbar_list_replay,
                },
            )
        };
        ready.then_some(frame)
    }

    /// True after a complete toolbar. The panel may keep the frame until its baseline is written.
    unsafe fn release(self, previous: *const recipe::Source) -> bool {
        xp_native_toolbar_release(core::mem::ManuallyDrop::new(self).0, previous)
    }
}

/// Heap that the direct toolbar holds beside its plan: the update and the layers, each with
/// its header. These numbers decide which plans are refused.
const BUDGET: usize = 24 * 1024 - 280 - 8 - 16;

/// The labels of the scene that is being painted.
struct Live<'a>(Loan<'a>);
impl recipe::Resources for Live<'_> {
    fn valid(&self, handle: u32, generation: u32) -> bool {
        use xp_ui::reader_chrome::toolbar::{CONTENTS, NEXT};
        generation == 1 && ((CONTENTS..=NEXT).contains(&handle) || !self.0.text(handle).is_null())
    }
    fn resolve(&self, command: &Command) -> Option<Leaf<'_>> {
        if command.kind == Kind::Bitmap as u8 {
            return Some(Leaf::Icon);
        }
        let text = self.0.text(command.resource);
        (!text.is_null()).then(|| Leaf::Text(unsafe { CStr::from_ptr(text.cast()) }))
    }
}

/// Record the toolbar and compact its scene into the receipt that replays it.
#[inline(never)]
unsafe fn record(
    request: &Request<'_>,
    view: &SceneView,
    paint: &Paint,
    layers: *mut Layers,
) -> Option<*const recipe::Source> {
    let loan = Loan::new(paint);
    let actions = request.labels.map(Actions::from);
    let (_, receipt) = recipe::prepare(
        &mut Device::new(Some(Staged(layers))),
        recipe::Arena {
            commands: view.commands.cast_mut(),
            count: view.command_count,
            end: loan.end().cast(),
        },
        &Live(loan),
        |handle| loan.text(handle),
        recipe::Request {
            reader: Ptr::new(ptr::from_ref(request.reader).cast()),
            actions: actions.as_ref(),
            dialog: Ptr::new(request.popup),
            replay: xp_toolbar_replay,
        },
        BUDGET,
        request.staged,
        || (*request.page).toolbar_image_state(),
    )?;
    (*layers).page = request.page.cast();
    Some(ptr::addr_of!((*receipt.as_ptr()).source))
}

/// The dialog the reader has open now, or null.
unsafe fn open_dialog(owner: &EpubSession) -> Raw {
    owner
        .overlay_popup(&owner.borrowed_resources())
        .map_or(ptr::null_mut(), |p| p.as_ptr())
}

// A released glyph cache has a new table generation but the same registered source faces.
unsafe fn font_identity(session: &EpubSession, commands: &[Command], extra: &[i32]) -> Option<u32> {
    let owner = session.resources.font_owner.get().cast();
    let _lease = crate::font_runtime::FontReadLease::acquire(owner)?;
    let mut fonts = super::render_resources::RegisteredFonts::new(owner, 2_166_136_261);
    for command in commands {
        if command.kind == Kind::TextHandle as u8 {
            fonts.include(command.font, false)?;
        }
    }
    for &font in extra {
        fonts.include(font, false)?;
    }
    Some(fonts.hash)
}
