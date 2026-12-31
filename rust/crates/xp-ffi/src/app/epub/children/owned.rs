#![allow(unsafe_code)]
extern crate alloc;

use super::{
    bookmark_owned::Bookmarks,
    chapters,
    child_result::ReaderChildResult,
    clipping_window,
    commands::Commands,
    menu::Items,
    selection_owned::{Footnote, Lookup, LookupData},
};
use crate::app::{abi, resources::Text, stable_owner::StableOwner, sync::ModelCell};
use alloc::boxed::Box;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    ptr::{self, NonNull},
};
use xp_ui::{
    model::ListState,
    reader::percent,
    reader_chrome::{self, hits, list, menu, toolbar},
    runtime::SceneGate,
    scene::Command,
    utility,
};

pub(super) use crate::app::stable_owner::allocate;

pub(crate) enum ReaderChild {
    Menu(StableOwner<Menu>),
    Chapters(StableOwner<Chapters>),
    Clippings(StableOwner<Clippings>),
    Bookmarks(StableOwner<Bookmarks>),
    Percent(StableOwner<Percent>),
    Qr(StableOwner<Qr>),
    Footnote(StableOwner<Footnote>),
    Lookup(Lookup),
    Clip(StableOwner<super::clip::Clip>),
}

impl ReaderChild {
    pub(crate) fn target(&self) -> ChildTarget {
        match self {
            Self::Menu(owner) => ChildTarget::Menu(owner.pointer()),
            Self::Chapters(owner) => ChildTarget::Chapters(owner.pointer()),
            Self::Clippings(owner) => ChildTarget::Clippings(owner.pointer()),
            Self::Bookmarks(owner) => ChildTarget::Bookmarks(owner.pointer()),
            Self::Percent(owner) => ChildTarget::Percent(owner.pointer()),
            Self::Qr(owner) => ChildTarget::Qr(owner.pointer()),
            Self::Footnote(owner) => ChildTarget::Footnote(owner.pointer()),
            Self::Lookup(owner) => ChildTarget::Lookup(owner.pointer()),
            Self::Clip(owner) => ChildTarget::Clip(owner.pointer()),
        }
    }

    #[cfg(test)]
    pub(super) unsafe fn take_result(&self) -> Option<ReaderChildResult> {
        unsafe { self.target().take_result() }
    }
}

// Points into the stable boxes, never into the movable Application owner enum.
#[derive(Clone, Copy)]
pub(crate) enum ChildTarget {
    Menu(NonNull<Menu>),
    Chapters(NonNull<Chapters>),
    Clippings(NonNull<Clippings>),
    Bookmarks(NonNull<Bookmarks>),
    Percent(NonNull<Percent>),
    Qr(NonNull<Qr>),
    Footnote(NonNull<Footnote>),
    Lookup(NonNull<LookupData>),
    Clip(NonNull<super::clip::Clip>),
}

impl ChildTarget {
    pub(crate) unsafe fn take_result(self) -> Option<ReaderChildResult> {
        let result = match self {
            Self::Bookmarks(owner) => {
                return unsafe { owner.as_ref().take_result() }.map(ReaderChildResult::Bookmarks)
            }
            Self::Menu(owner) => unsafe { &owner.as_ref().result },
            Self::Chapters(owner) => unsafe { &owner.as_ref().result },
            Self::Clippings(owner) => unsafe { &owner.as_ref().result },
            Self::Percent(owner) => unsafe { &owner.as_ref().result },
            Self::Qr(owner) => unsafe { &owner.as_ref().result },
            Self::Footnote(owner) => unsafe { &owner.as_ref().result },
            Self::Lookup(owner) => unsafe { &owner.as_ref().result },
            Self::Clip(owner) => unsafe { &owner.as_ref().result },
        };
        unsafe { (*result.get()).take() }
    }
}

pub(super) struct ListPublication {
    pub(super) state: reader_chrome::ListModel,
    pub(super) hits: hits::Layout,
    pub(super) ready: bool,
    pub(super) gate: SceneGate,
}
impl ListPublication {
    pub(super) unsafe fn initialize(out: *mut Self, selected: i32) {
        ptr::addr_of_mut!((*out).state).write(reader_chrome::ListModel::new(selected));
        ptr::addr_of_mut!((*out).hits).write(hits::Layout::default());
        ptr::addr_of_mut!((*out).ready).write(false);
        ptr::addr_of_mut!((*out).gate).write(SceneGate::default());
    }
}

pub(super) struct ListFrame {
    pub(super) commands: Commands,
    pub(super) theme: list::Theme,
    // On a wide host the displayed record outgrows the device's theme loan.
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare"),
        target_pointer_width = "64"
    ))]
    pub(super) shown: core::mem::MaybeUninit<super::displayed::Record>,
    pub(super) next: reader_chrome::ListModel,
    pub(super) next_hits: hits::Layout,
    pub(super) consumed_scroll: i32,
}
#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(feature = "simple-band-compare")
))]
impl Drop for ListFrame {
    fn drop(&mut self) {
        self.forget_source();
    }
}
impl ListFrame {
    pub(super) fn present_popup(
        &self,
        parent: &super::super::EpubSession,
        handle: NonNull<c_void>,
    ) -> bool {
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        {
            #[cfg(target_pointer_width = "64")]
            let slot: *const c_void = core::ptr::from_ref(&self.shown).cast();
            #[cfg(not(target_pointer_width = "64"))]
            let slot: *const c_void = core::ptr::from_ref(&self.theme).cast();
            return unsafe { parent.present_list_popup(handle, slot) };
        }
        #[cfg(not(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        )))]
        {
            let _ = (handle, parent);
            false
        }
    }
    pub(super) fn forget_source(&self) {
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        crate::app::scene::shown_list::withdraw(
            #[cfg(target_pointer_width = "64")]
            ptr::from_ref(&self.shown).cast::<super::displayed::Record>(),
            #[cfg(not(target_pointer_width = "64"))]
            ptr::from_ref(&self.theme).cast::<super::displayed::Record>(),
        );
    }
    pub(super) unsafe fn initialize(out: *mut Self, start: u16) {
        ptr::addr_of_mut!((*out).commands).write(Commands::new(start));
        ptr::addr_of_mut!((*out).theme).write(list::Theme::default());
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare"),
            target_pointer_width = "64"
        ))]
        ptr::addr_of_mut!((*out).shown).write(core::mem::MaybeUninit::uninit());
        ptr::addr_of_mut!((*out).next).write(reader_chrome::ListModel::new(0));
        ptr::addr_of_mut!((*out).next_hits).write(hits::Layout::default());
        ptr::addr_of_mut!((*out).consumed_scroll).write(0);
    }
}

pub(super) struct MenuPublication {
    pub(super) list: ListPublication,
    pub(super) menu: menu::State,
}
pub(super) struct MenuFrame {
    pub(super) list: ListFrame,
    pub(super) menu: menu::State,
}
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum MenuOption {
    Orientation,
    AutoTurn,
}
pub(super) struct MenuPopup {
    pub(super) handle: Option<NonNull<c_void>>,
    pub(super) parent: *const c_void,
    pub(super) option: MenuOption,
}
pub(crate) struct Menu {
    pub(super) model: ModelCell<MenuPublication>,
    pub(super) frame: UnsafeCell<MenuFrame>,
    pub(super) items: Items,
    pub(super) title: Text,
    pub(super) progress: Text,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
    pub(super) popup: UnsafeCell<MenuPopup>,
}
impl Menu {
    #[inline(never)]
    pub(super) fn try_new(
        runtime: &'static abi::Runtime,
        items: Items,
        title: Text,
        progress: Text,
        orientation: u8,
        selected: i32,
    ) -> Option<Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                ModelCell::initialize(ptr::addr_of_mut!((*out).model), runtime, |model| {
                    ListPublication::initialize(ptr::addr_of_mut!((*model).list), selected);
                    ptr::addr_of_mut!((*model).menu).write(menu::State::new(orientation));
                });
                let frame = ptr::addr_of_mut!((*out).frame).cast::<MenuFrame>();
                ListFrame::initialize(ptr::addr_of_mut!((*frame).list), 48);
                ptr::addr_of_mut!((*frame).menu).write(menu::State::new(orientation));
                ptr::addr_of_mut!((*out).items).write(items);
                ptr::addr_of_mut!((*out).title).write(title);
                ptr::addr_of_mut!((*out).progress).write(progress);
                ptr::addr_of_mut!((*out).result).write(UnsafeCell::new(None));
                ptr::addr_of_mut!((*out).popup).write(UnsafeCell::new(MenuPopup {
                    handle: None,
                    parent: core::ptr::null(),
                    option: MenuOption::Orientation,
                }));
            })
        }
    }
}

pub(super) struct ChapterFrame {
    pub(super) list: ListFrame,
    pub(super) window: chapters::Window,
}
pub(crate) struct Chapters {
    pub(super) model: ModelCell<ListPublication>,
    pub(super) frame: UnsafeCell<ChapterFrame>,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
}
impl Chapters {
    pub(super) fn try_new(runtime: &'static abi::Runtime, selected: i32) -> Option<Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                ModelCell::initialize(ptr::addr_of_mut!((*out).model), runtime, |model| {
                    ListPublication::initialize(model, selected);
                });
                let frame = ptr::addr_of_mut!((*out).frame).cast::<ChapterFrame>();
                ListFrame::initialize(ptr::addr_of_mut!((*frame).list), 32);
                chapters::Window::initialize(ptr::addr_of_mut!((*frame).window));
                ptr::addr_of_mut!((*out).result).write(UnsafeCell::new(None));
            })
        }
    }
}

pub(super) struct ClippingFrame {
    pub(super) list: ListFrame,
    pub(super) window: clipping_window::Window,
    pub(super) initial: bool,
}
pub(crate) struct Clippings {
    pub(super) model: ModelCell<ListPublication>,
    pub(super) frame: UnsafeCell<ClippingFrame>,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
    pub(super) popup: ClippingPopup,
}
#[derive(Clone, Copy)]
pub(super) enum ClippingOption {
    Open,
    Delete,
}
// Only the native popup and its retained parent need a raw loan. The choice
// callback can write a scalar without borrowing either of them.
#[derive(Default)]
pub(super) struct PopupTarget {
    pub(super) handle: Option<NonNull<c_void>>,
    pub(super) parent: *const c_void,
}
pub(super) struct ClippingPopup {
    pub(super) target: UnsafeCell<PopupTarget>,
    pub(super) option: Cell<ClippingOption>,
    pub(super) choice: Cell<Option<i32>>,
    pub(super) confirming_delete: Cell<bool>,
}
impl Clippings {
    pub(super) fn try_new(runtime: &'static abi::Runtime) -> Option<Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                ModelCell::initialize(ptr::addr_of_mut!((*out).model), runtime, |model| {
                    ListPublication::initialize(model, 0);
                });
                let frame = ptr::addr_of_mut!((*out).frame).cast::<ClippingFrame>();
                ListFrame::initialize(ptr::addr_of_mut!((*frame).list), 32);
                clipping_window::Window::initialize(ptr::addr_of_mut!((*frame).window));
                ptr::addr_of_mut!((*frame).initial).write(true);
                ptr::addr_of_mut!((*out).result).write(UnsafeCell::new(None));
                ptr::addr_of_mut!((*out).popup).write(ClippingPopup {
                    target: UnsafeCell::new(PopupTarget::default()),
                    option: Cell::new(ClippingOption::Open),
                    choice: Cell::new(None),
                    confirming_delete: Cell::new(false),
                });
            })
        }
    }
}

pub(super) struct PercentPublication {
    pub(super) state: percent::State,
    pub(super) controls: Option<percent::Controls>,
    pub(super) edge_buttons: bool,
}
pub(super) struct Fixed<const N: usize> {
    pub(super) bytes: [u8; N],
    pub(super) len: usize,
}
pub(super) struct PercentLabels {
    pub(super) readout: Fixed<16>,
    pub(super) front: Fixed<64>,
    pub(super) side: Fixed<64>,
    pub(super) keypad: Fixed<64>,
}
const PERCENT_COMMANDS: usize = 4 + 12 * 3 + 1;
pub(super) struct PercentFrame {
    pub(super) commands: [Command; PERCENT_COMMANDS],
    pub(super) labels: PercentLabels,
    pub(super) controls: percent::Controls,
    pub(super) layout: utility::Layout,
    // The menu overlay and the fallback dialog borrow this storage in turn.
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare"),
        target_pointer_width = "64"
    ))]
    pub(super) shown: core::mem::MaybeUninit<super::displayed::Record>,
}
pub(crate) struct Percent {
    pub(super) leaves: Option<&'static crate::app::epub::abi::XpEpubLeaves>,
    pub(super) model: ModelCell<PercentPublication>,
    pub(super) frame: UnsafeCell<PercentFrame>,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
}
impl Percent {
    pub(super) fn input(&self, input: xp_ui::model::Input, edge_buttons: bool) -> percent::Update {
        self.model.with(|model| {
            model.state.update(
                input,
                model.controls.as_ref().map(percent::Controls::as_slice),
                edge_buttons,
            )
        })
    }

    pub(super) fn begin_render(&self, touch: bool) -> percent::State {
        self.model.with(|model| {
            if touch {
                model.state.enable_touch();
            }
            model.state.render_begin();
            model.state
        })
    }

    // The completed controls publish without overwriting input received during paint.
    pub(super) fn publish(&self, controls: percent::Controls) {
        self.model.with(|model| model.controls = Some(controls));
    }

    pub(super) fn try_new(
        runtime: &'static abi::Runtime,
        value: i32,
        leaves: Option<&'static crate::app::epub::abi::XpEpubLeaves>,
    ) -> Option<Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                ptr::addr_of_mut!((*out).leaves).write(leaves);
                ptr::addr_of_mut!((*out).model).write(ModelCell::new(
                    PercentPublication {
                        state: percent::State::new(value),
                        controls: None,
                        edge_buttons: false,
                    },
                    runtime,
                ));
                let frame = ptr::addr_of_mut!((*out).frame).cast::<PercentFrame>();
                for index in 0..PERCENT_COMMANDS {
                    ptr::addr_of_mut!((*frame).commands)
                        .cast::<Command>()
                        .add(index)
                        .write(Command::default());
                }
                // The backing arrays and lengths are all valid when zeroed.
                ptr::addr_of_mut!((*frame).labels).write_bytes(0, 1);
                ptr::addr_of_mut!((*frame).controls).write(percent::Controls::default());
                ptr::addr_of_mut!((*frame).layout).write(utility::Layout::default());
                // The wide shown field is MaybeUninit. Its storage stays uninitialized
                // until the first publication.
                ptr::addr_of_mut!((*out).result).write(UnsafeCell::new(None));
            })
        }
    }
}

pub(super) struct QrFrame {
    pub(super) commands: Commands,
    pub(super) layout: utility::Layout,
    // The four commands and payload stay live alongside their display record.
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare"),
        target_pointer_width = "64"
    ))]
    pub(super) shown: core::mem::MaybeUninit<super::qr::replay::Shown>,
}
pub(super) struct QrPublication {
    pub(super) state: utility::State,
    pub(super) gate: SceneGate,
}
pub(crate) struct Qr {
    pub(super) model: ModelCell<QrPublication>,
    pub(super) frame: UnsafeCell<QrFrame>,
    pub(super) payload: Text,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
}
// Expand the initializer at the allocation site. No intermediate frame on the C3 stack.
macro_rules! qr_frame {
    () => {
        QrFrame {
            commands: Commands::fixed(4),
            layout: utility::Layout::default(),
            #[cfg(all(
                feature = "display-uc8253",
                crust_shipping,
                not(feature = "simple-band-compare"),
                target_pointer_width = "64"
            ))]
            shown: core::mem::MaybeUninit::uninit(),
        }
    };
}

impl Qr {
    pub(super) fn try_new(runtime: &'static abi::Runtime, payload: Text) -> Option<Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                out.write(Self {
                    model: ModelCell::new(
                        QrPublication {
                            state: utility::State {
                                kind: utility::Screen::Qr as u8,
                                ..Default::default()
                            },
                            gate: SceneGate::default(),
                        },
                        runtime,
                    ),
                    frame: UnsafeCell::new(qr_frame!()),
                    payload,
                    result: UnsafeCell::new(None),
                });
            })
        }
    }
}

#[derive(Default)]
pub(super) struct ToolbarRow {
    pub(super) label: Text,
    pub(super) value: Text,
    pub(super) toggle: bool,
    pub(super) checked: bool,
}
pub(super) struct ToolbarPublication {
    pub(super) navigation: ListState,
    pub(super) contact: toolbar::Contact,
    pub(super) hits: hits::Layout,
    pub(super) ready: bool,
}
pub(in crate::app::epub) struct ToolbarFrame {
    pub(super) commands: Commands,
    pub(super) theme: list::Theme,
    pub(super) rows: [ToolbarRow; 16],
    pub(super) first: u16,
    pub(super) count: u16,
    pub(super) page_indicator: [u8; 16],
    pub(super) next: ListState,
    pub(super) next_hits: hits::Layout,
}
impl ToolbarFrame {
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(in crate::app::epub) fn staged_bytes(&self) -> usize {
        // Charge the saved model and each live allocation until the new receipt commits.
        let charge = |bytes| if bytes == 0 { 0 } else { bytes + 8 };
        let mut used = charge(core::mem::size_of::<Self>())
            + charge(core::mem::size_of_val(self.commands.as_slice()));
        for row in &self.rows {
            used += charge(row.label.allocated_bytes()) + charge(row.value.allocated_bytes());
        }
        used
    }

    unsafe fn initialize(frame: *mut Self) {
        ptr::addr_of_mut!((*frame).commands).write(Commands::new(24));
        ptr::addr_of_mut!((*frame).theme).write(list::Theme::default());
        for index in 0..16 {
            ptr::addr_of_mut!((*frame).rows)
                .cast::<ToolbarRow>()
                .add(index)
                .write(ToolbarRow::default());
        }
        ptr::addr_of_mut!((*frame).first).write(0);
        ptr::addr_of_mut!((*frame).count).write(0);
        ptr::addr_of_mut!((*frame).page_indicator).write([0; 16]);
        ptr::addr_of_mut!((*frame).next).write(ListState::new(0));
        ptr::addr_of_mut!((*frame).next_hits).write(hits::Layout::default());
    }
}

pub(crate) struct Toolbar {
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(in crate::app::epub) damage: UnsafeCell<crate::app::column_damage::Visit>,
    pub(super) model: ModelCell<ToolbarPublication>,
    pub(super) frame: UnsafeCell<ToolbarFrame>,
}
impl Toolbar {
    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(in crate::app::epub) unsafe fn stage_replacement(&self) -> Option<Box<ToolbarFrame>> {
        let mut previous = allocate(|frame: *mut ToolbarFrame| ToolbarFrame::initialize(frame))?;
        core::ptr::swap_nonoverlapping(self.frame.get(), &mut *previous, 1);
        Some(previous)
    }

    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(in crate::app::epub) unsafe fn restore_replacement(&self, mut previous: Box<ToolbarFrame>) {
        core::ptr::swap_nonoverlapping(self.frame.get(), &mut *previous, 1);
    }

    pub(super) fn reset_navigation(&self, selected: i32, top: i32) {
        self.model.with(|model| {
            xp_ui::reader::input::toolbar_reset(&mut model.navigation);
            model.navigation.selected = selected;
            model.navigation.top = top;
        });
    }

    pub(super) fn visible_rows(&self) -> i32 {
        self.model
            .with(|model| xp_ui::reader::input::toolbar_page_rows(&model.navigation))
    }

    pub(super) fn scroll(&self, delta: i32, count: i32) -> bool {
        self.model
            .with(|model| xp_ui::reader::input::toolbar_scroll(&mut model.navigation, delta, count))
    }

    // The copy of the hit layout must not lie under the toolbar paint.
    #[inline(never)]
    pub(super) fn publish(&self, painted: &ListState, hits: &hits::Layout) {
        self.model.with(|model| {
            xp_ui::reader::input::toolbar_publish(&mut model.navigation, painted);
            model.hits = *hits;
            model.ready = true;
        });
    }

    pub(super) fn try_new(runtime: &'static abi::Runtime) -> Option<Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                #[cfg(all(
                    feature = "display-uc8253",
                    crust_shipping,
                    not(feature = "reader-strips"),
                    not(feature = "app-test")
                ))]
                ptr::addr_of_mut!((*out).damage).write(UnsafeCell::default());
                ptr::addr_of_mut!((*out).model).write(ModelCell::new(
                    ToolbarPublication {
                        navigation: ListState::new(0),
                        contact: toolbar::Contact::default(),
                        hits: hits::Layout::default(),
                        ready: false,
                    },
                    runtime,
                ));
                let frame = ptr::addr_of_mut!((*out).frame).cast::<ToolbarFrame>();
                ToolbarFrame::initialize(frame);
            })
        }
    }
}
