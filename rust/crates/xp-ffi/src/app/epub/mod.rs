use session_section::Section as ReaderSection;
extern crate alloc;
pub(super) mod abi;
#[cfg(feature = "display-uc8253")]
pub(super) mod band_geometry;
mod base;
mod book;
pub(super) mod book_owner;
mod book_render;
mod bookmark_storage;
mod bookmarks;
mod build;
mod child;
mod child_result;
pub(super) mod children;
mod clipping;
#[cfg(not(feature = "app-test"))]
pub(in crate::app) mod details;
mod end_menu;
#[cfg(any(not(feature = "app-test"), feature = "chapter-test"))]
pub(in crate::app) mod events;
mod fonts;
mod geometry;
mod guarded;
mod idle;
pub(in crate::app) mod input_ports;
mod leaves;
mod lifetime;
mod links;
#[cfg(not(feature = "app-test"))]
mod live_settings;
pub(super) mod logging;
mod loop_input;
mod loop_maintenance;
mod loop_owner;
#[cfg(not(feature = "app-test"))]
pub(super) mod manual_sync;
mod menu;
mod menu_more;
mod navigation;
pub(super) mod option_popup;
mod overlay;
mod overlay_actions;
mod overlay_input;
mod overlay_view;
mod ownership;
mod page;
mod page_owner;
mod page_records;
mod page_view;
mod persistence;
mod ports;
mod position;
#[allow(dead_code)]
mod progress_mapping;
#[allow(dead_code)]
mod progress_native;
mod projection;
pub(super) mod read_folder;
mod readings;
mod recovery;
mod rejected_input;
mod render;
mod render_physical;
mod render_resources;
#[cfg(not(feature = "app-test"))]
pub(super) use render_resources::physical as display;
mod render_scope;
mod section_owner;
mod selection_metadata;
pub(super) mod session_book;
mod session_section;
mod settings;
mod state;
mod storage;
#[cfg(not(feature = "app-test"))]
mod stores;
#[cfg(feature = "app-test")]
#[path = "test_support/legacy_stores.rs"]
mod stores;
mod sync;
#[cfg(feature = "app-test")]
mod test_support;
pub(super) mod text;
#[cfg(any(not(feature = "app-test"), feature = "chapter-test"))]
mod text_preview;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none",
    not(feature = "app-test")
))]
mod toolbar_bands;
mod view_values;
#[cfg(target_os = "none")]
mod vocabulary;
#[cfg(not(feature = "app-test"))]
pub(crate) mod xtc;
#[cfg(feature = "app-test")]
pub(crate) mod xtc_fixture;

use super::{abi as app_abi, resources::Text};
use alloc::{alloc::alloc, boxed::Box};
use core::{alloc::Layout, cell::UnsafeCell, ffi::c_void, marker::PhantomData, ptr::NonNull};
use guarded::GuardedCell;
use state::{SectionFacts, State};

pub(super) struct PendingSleep {
    path: Text,
    account: alloc::vec::Vec<u8>,
    local: xp_core::sync::mapping::Position,
}

pub(super) struct EpubSession {
    #[cfg(feature = "app-test")]
    clipping_fixture: test_support::clipping_store::Fixture,
    #[cfg(feature = "app-test")]
    legacy_children: core::cell::Cell<Option<test_support::legacy_children::LegacyChildren>>,
    path: UnsafeCell<Text>,
    #[cfg(feature = "app-test")]
    book_factory: session_book::Factory,
    #[cfg(feature = "app-test")]
    legacy_fixture: UnsafeCell<core::mem::MaybeUninit<session_book::Loaded>>,
    #[cfg(feature = "app-test")]
    legacy_pages: core::cell::Cell<Option<&'static test_support::legacy_page::LegacyPageServices>>,
    state: UnsafeCell<State>,
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    recovery: Option<Box<UnsafeCell<state::PageRecovery>>>,
    guarded: GuardedCell,
    leaves: &'static abi::XpEpubLeaves,
    input_services: core::cell::OnceCell<&'static xp_ui::reader::input::Services>,
    runtime: &'static app_abi::Runtime,
    resources: &'static app_abi::Resources,
    #[cfg(feature = "app-test")]
    estimate_observer: Option<test_support::EstimateObserver>,
    #[cfg(feature = "app-test")]
    building_observer: Option<test_support::BuildingObserver>,
    #[cfg(feature = "app-test")]
    deferred_override: Option<test_support::DeferredOverride>,
    #[cfg(feature = "app-test")]
    lifetime_overrides: Option<test_support::LifetimeOverrides>,
    #[cfg(feature = "app-test")]
    bookmark_overrides: Option<test_support::BookmarkOverrides>,
    #[cfg(feature = "app-test")]
    settings_overrides: Option<test_support::settings::Overrides>,
    #[cfg(feature = "app-test")]
    projection_hooks: Option<test_support::ProjectionHooks>,
    #[cfg(feature = "app-test")]
    navigation_hooks: Option<test_support::NavigationHooks>,
    #[cfg(feature = "app-test")]
    base_hooks: Option<test_support::BaseHooks>,
    #[cfg(feature = "app-test")]
    clipping_hooks: Option<test_support::ClippingHooks>,
    #[cfg(feature = "app-test")]
    view_value_hooks: Option<test_support::ViewValueHooks>,
    #[cfg(feature = "app-test")]
    render_hooks: Option<test_support::RenderHooks>,
    #[cfg(feature = "app-test")]
    overlay_view_hooks: Option<test_support::OverlayViewHooks>,
    #[cfg(feature = "app-test")]
    overlay_hooks: Option<test_support::OverlayHooks>,
    #[cfg(feature = "app-test")]
    book_render_hooks: Option<test_support::BookRenderHooks>,
    #[cfg(feature = "app-test")]
    child_hooks: Option<test_support::ChildHooks>,
    #[cfg(feature = "app-test")]
    menu_hooks: Option<test_support::MenuHooks>,
    #[cfg(feature = "app-test")]
    overlay_input_hooks: Option<test_support::OverlayInputHooks>,
    #[cfg(feature = "app-test")]
    loop_hooks: Option<test_support::LoopHooks>,
}

// This capability cannot move to another task. Native render borrows its lock;
// loop operations own a token and release it when this scope ends.
struct ResourceAccess<'a> {
    owner: &'a EpubSession,
    token: Option<NonNull<c_void>>,
    task: PhantomData<*mut ()>,
}

impl Drop for ResourceAccess<'_> {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            unsafe { (self.owner.runtime.render_unlock)(token.as_ptr()) };
        }
    }
}

impl EpubSession {
    pub(super) fn try_new(
        path: &[u8],
        fast_initial: bool,
        frequency: i32,
        leaves: &'static abi::XpEpubLeaves,
        runtime: &'static app_abi::Runtime,
        resources: &'static app_abi::Resources,
    ) -> Option<Box<Self>> {
        let path = Text::copy(path).ok()?;
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        let recovery = {
            use render_resources::physical::{Physical, Query};
            if leaves.query(Query::UsesBandPath) != 0 {
                Some(unsafe {
                    super::stable_owner::allocate(|p: *mut UnsafeCell<state::PageRecovery>| {
                        p.write(Default::default())
                    })
                }?)
            } else {
                None
            }
        };
        let owner = NonNull::new(unsafe { alloc(Layout::new::<Self>()) }.cast::<Self>())?;
        // Construction runs on the loop task, before publishing this allocation.
        unsafe {
            let ptr = owner.as_ptr();
            core::ptr::addr_of_mut!((*ptr).path).write(UnsafeCell::new(path));
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).book_factory).write(session_book::Factory::Reader);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).legacy_fixture)
                .write(UnsafeCell::new(core::mem::MaybeUninit::uninit()));
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).legacy_pages).write(core::cell::Cell::new(None));
            core::ptr::addr_of_mut!((*ptr).state)
                .write(UnsafeCell::new(State::new(fast_initial, frequency)));
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                not(feature = "app-test")
            ))]
            core::ptr::addr_of_mut!((*ptr).recovery).write(recovery);
            GuardedCell::initialize(core::ptr::addr_of_mut!((*ptr).guarded));
            core::ptr::addr_of_mut!((*ptr).leaves).write(leaves);
            core::ptr::addr_of_mut!((*ptr).input_services).write(core::cell::OnceCell::new());
            core::ptr::addr_of_mut!((*ptr).runtime).write(runtime);
            core::ptr::addr_of_mut!((*ptr).resources).write(resources);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).estimate_observer).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).building_observer).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).deferred_override).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).lifetime_overrides).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).bookmark_overrides).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).settings_overrides).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).projection_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).navigation_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).base_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).clipping_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).clipping_fixture)
                .write(test_support::clipping_store::Fixture::new(runtime));
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).view_value_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).render_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).overlay_view_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).overlay_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).book_render_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).child_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).legacy_children).write(core::cell::Cell::new(None));
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).menu_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).overlay_input_hooks).write(None);
            #[cfg(feature = "app-test")]
            core::ptr::addr_of_mut!((*ptr).loop_hooks).write(None);
            Some(Box::from_raw(ptr))
        }
    }

    // Only bounded scalar work is allowed here. R cannot borrow from State.
    #[optimize(speed)]
    fn model<R>(&self, update: impl FnOnce(&mut State) -> R) -> R {
        struct Unlock(&'static app_abi::Runtime);
        impl Drop for Unlock {
            fn drop(&mut self) {
                unsafe { (self.0.model_unlock)() };
            }
        }
        unsafe { (self.runtime.model_lock)() };
        let _unlock = Unlock(self.runtime);
        update(unsafe { &mut *self.state.get() })
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    fn with_recovery<R>(
        &self,
        update: impl FnOnce(&mut State, &mut state::PageRecovery) -> R,
    ) -> Option<R> {
        let recovery = self.recovery.as_ref()?;
        Some(self.model(|state| update(state, unsafe { &mut *recovery.get() })))
    }

    fn set_child_intent(&self, intent: state::ChildIntent) {
        // The outgoing visit can own heap storage. Drop it outside the model lock.
        drop(self.model(|state| core::mem::replace(&mut state.child, intent)));
    }

    fn lock_resources(&self) -> ResourceAccess<'_> {
        let token = NonNull::new(unsafe { (self.runtime.render_lock)() })
            .expect("reader resource lock failed");
        ResourceAccess {
            owner: self,
            token: Some(token),
            task: PhantomData,
        }
    }

    fn try_resources(&self) -> Option<ResourceAccess<'_>> {
        let token = NonNull::new(unsafe { (self.runtime.render_try_lock)() })?;
        Some(ResourceAccess {
            owner: self,
            token: Some(token),
            task: PhantomData,
        })
    }

    // The app render/exit caller holds the native lock until this scope ends.
    unsafe fn borrowed_resources(&self) -> ResourceAccess<'_> {
        ResourceAccess {
            owner: self,
            token: None,
            task: PhantomData,
        }
    }

    fn entry_resources(&self) -> ResourceAccess<'_> {
        assert!(!self.model(|state| state.ready));
        // Render returns before resources until ready, so entry has sole access.
        ResourceAccess {
            owner: self,
            token: None,
            task: PhantomData,
        }
    }

    fn check_resources(&self, access: &ResourceAccess<'_>) {
        assert!(core::ptr::eq(self, access.owner));
    }

    // Entry alone owns the unpublished model; do not acquire a runtime lock here.
    unsafe fn initialize_refresh_counter(&self, frequency: i32) {
        (*self.state.get()).base.refresh_counter = frequency.max(2);
    }

    // Call after each Section mutation, before releasing the resource lock.
    // Loop readers only receive these values, never Section's build pointers.
    fn publish_section(&self, access: &ResourceAccess<'_>) {
        let facts = self.section(access).map(|section| unsafe {
            SectionFacts {
                pages: ReaderSection::page_count(section),
                estimated_pages: ReaderSection::estimated_pages(section),
                building: ReaderSection::building(section),
                #[cfg(feature = "app-test")]
                complete: ReaderSection::complete(section),
                partial: ReaderSection::partial(section),
            }
        });
        self.model(|state| state.facts.section = facts);
    }

    fn drop_section(&self, access: &ResourceAccess<'_>) {
        let section = self.take_section(access);
        self.model(|state| {
            state.facts.section = None;
            #[cfg(feature = "display-uc8253")]
            {
                #[cfg(not(feature = "reader-strips"))]
                {
                    state.retry_render = false;
                }
            }
        });
        if let Some(section) = section {
            drop(section);
        }
    }
}

#[cfg(feature = "app-test")]
pub(super) use test_support::legacy_book::LegacyBookServices;

pub(super) mod status_paint;

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none"
))]
pub(crate) unsafe fn reader_image_fingerprint(reader: *const c_void, layout: u32) -> Option<u32> {
    let reader = reader.cast::<EpubSession>().as_ref()?;
    let receipt = reader
        .page_resources(&reader.borrowed_resources())
        .receipt()?;
    (receipt.source_crc == layout).then_some(receipt.images?.fingerprint)
}

#[cfg(feature = "serial-control")]
impl EpubSession {
    // The control snapshot borrows the caller's render lock throughout.
    pub(super) unsafe fn control_busy(&self) -> bool {
        self.skip_loop_delay()
            || self.model(|state| {
                #[cfg(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    target_os = "none",
                    not(feature = "app-test")
                ))]
                if state.toolbar_retry != toolbar_bands::Pending::None {
                    return true;
                }
                state.build_popup
                    || state.manual_turn != 0
                    // Only a chapter load takes the page. Back on "End of book" sets it
                    // while the last chapter is still loaded, so there it is no work.
                    || (state.deferred.page.is_some() && state.facts.section.is_none())
                    || state.deferred.offset.is_some()
                    || state.deferred.percent
            })
            || !self.anchor_is_empty(&self.borrowed_resources())
    }
}

/// The viewer lends its image through the owner of the reader action labels.
/// The sleep screen gives up the reader page that its consumers shared.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
pub(in crate::app) use self::{
    render::{
        actions::{replay as replay_labels, Source as LabelledSource},
        pages::xp_epub_sleep_end as end_sleep_page,
    },
    render_resources::ActionLabels,
};
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
pub(in crate::app) use children::{percent_leaf, percent_page};
