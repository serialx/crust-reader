#![allow(unsafe_code)]
use super::{
    menu::{Flags, Items},
    owned::Fixed,
    owned::{Chapters, Clippings, Menu, Percent, Qr, ReaderChild},
};
use crate::app::{
    epub::{abi, state::ChildIntent, EpubSession},
    resources::Text,
    stable_owner::StableOwner,
    Owner,
};
use core::{fmt::Write, ptr::NonNull};
use xp_core::i18n::ids;
use xp_ui::app::Transition;

pub(super) fn menu_progress(
    services: &crate::app::abi::Resources,
    display_page: i32,
    pages: i32,
    book_percent: i32,
    known_percent: bool,
) -> Option<Text> {
    let mut current = Fixed::<16>::new();
    let mut total = Fixed::<16>::new();
    let mut percent = Fixed::<16>::new();
    write!(current, "{}", display_page).ok()?;
    write!(total, "{}", pages).ok()?;
    if known_percent {
        write!(percent, "{}", book_percent).ok()?;
    }
    let translated = |id| unsafe { services.translate(id).bytes().unwrap_or_default() };
    let mut progress = Text::default();
    let chapter = pages > 0;
    progress
        .assign_parts(&[
            if chapter {
                translated(ids::STR_CHAPTER_PREFIX)
            } else {
                b""
            },
            if chapter {
                unsafe { current.wire().bytes() }?
            } else {
                b""
            },
            if chapter { b"/" } else { b"" },
            if chapter {
                unsafe { total.wire().bytes() }?
            } else {
                b""
            },
            if chapter && known_percent {
                translated(ids::STR_PAGES_SEPARATOR)
            } else {
                b""
            },
            if known_percent {
                translated(ids::STR_BOOK_PREFIX)
            } else {
                b""
            },
            unsafe { percent.wire().bytes() }?,
            if known_percent { b"%" } else { b"" },
        ])
        .ok()?;
    Some(progress)
}

impl EpubSession {
    fn reader_menu_can_sync(&self) -> bool {
        if self.leaves.sync_credentials() {
            return true;
        }
        unsafe { crate::plugin::has_event_subscriber((self.leaves.subscribers)().cast()) }
    }

    pub(in crate::app::epub) fn reader_menu_items(
        &self,
        footnotes: bool,
        bookmarks: bool,
        clippings: bool,
    ) -> Items {
        let mut input = core::mem::MaybeUninit::uninit();
        unsafe { self.leaves.input_facts(input.as_mut_ptr()) };
        let input = unsafe { input.assume_init() };
        Items::new(Flags {
            footnotes,
            bookmarks,
            clippings,
            switch_owns_night: input.slide_owns_night != 0,
            frontlight: unsafe { (self.runtime.frontlight_present)() } != 0
                && input.slide_owns_light == 0,
            bluetooth: input.ble_paired != 0 && self.radio_status().compiled_in != 0,
            dictionary: self.settings(false).dictionary_available != 0,
            sync: self.reader_menu_can_sync(),
        })
    }

    #[cfg(not(feature = "app-test"))]
    #[inline(never)]
    pub(in crate::app::epub) fn launch_owned_text_settings(&self, from_overlay: bool) {
        let Some(owner) = super::text::Owner::new(self.runtime) else {
            self.request_update();
            return;
        };
        self.set_child_intent(ChildIntent::TextSettings { from_overlay });
        crate::app::app()
            .expect("application initialized")
            .push_text_settings(owner);
    }

    pub(in crate::app::epub) fn push_owned_child(
        &self,
        child: Option<ReaderChild>,
        intent: ChildIntent,
    ) {
        let Some(child) = child else {
            self.request_update();
            return;
        };
        let app = crate::app::app().expect("application initialized");
        self.set_child_intent(intent);
        app.input.borrow_mut().reset();
        app.navigation.queue(Transition::Push(Owner::ReaderChild {
            child,
            parent: NonNull::from(self),
        }));
    }

    pub(in crate::app::epub) fn launch_owned_menu(
        &self,
        args: &abi::XpEpubMenuArgs,
        known_percent: bool,
    ) {
        let owner = (|| {
            let title = Text::copy(unsafe { args.title.bytes() }?).ok()?;
            let progress = menu_progress(
                self.resources,
                args.display_page,
                args.pages,
                args.percent,
                known_percent,
            )?;
            let items = self.reader_menu_items(
                args.footnotes != 0,
                args.bookmarks != 0,
                args.clippings != 0,
            );
            let selected = items.selected_index(self.model(|state| state.selected_menu_action));
            Menu::try_new(
                self.runtime,
                items,
                title,
                progress,
                args.orientation,
                selected,
            )
        })();
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        let background = {
            use super::super::render_resources::physical::{Physical, Query};
            if owner.is_some() && self.leaves.query(Query::UsesBandPath) != 0 {
                super::menu_underlay::Visit::new(
                    args.display_page,
                    args.pages,
                    known_percent.then_some(args.percent),
                )
            } else {
                None
            }
        };
        #[cfg(not(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        )))]
        let background = ();
        self.push_owned_child(
            owner.map(StableOwner::from).map(ReaderChild::Menu),
            ChildIntent::Menu(background),
        );
    }

    pub(in crate::app::epub) fn launch_owned_chapters(&self, selected: i32) {
        self.push_owned_child(
            Chapters::try_new(self.runtime, selected)
                .map(StableOwner::from)
                .map(ReaderChild::Chapters),
            ChildIntent::Chapter,
        );
    }
    pub(in crate::app::epub) fn launch_owned_clippings(&self) {
        let Some(owner) = Clippings::try_new(self.runtime) else {
            self.loop_log_at(1, b"CLIP", &[b"OOM: clipping list"]);
            return;
        };
        self.push_owned_child(
            Some(ReaderChild::Clippings(StableOwner::from(owner))),
            ChildIntent::Clippings,
        );
    }

    #[inline(never)]
    pub(in crate::app::epub) fn launch_owned_bookmarks(&self) {
        self.push_owned_child(
            super::bookmark_owned::Bookmarks::try_new(self.runtime)
                .map(StableOwner::from)
                .map(ReaderChild::Bookmarks),
            ChildIntent::Bookmarks,
        );
    }

    pub(in crate::app::epub) fn launch_owned_percent(
        &self,
        value: i32,
        background: super::super::state::MenuBackground,
    ) {
        let owner = Percent::try_new(self.runtime, value, Some(self.leaves));
        self.push_owned_child(
            owner.map(StableOwner::from).map(ReaderChild::Percent),
            ChildIntent::Percent(background),
        );
    }
    pub(in crate::app::epub) fn launch_owned_qr(&self, payload: Text) {
        self.push_owned_child(
            Qr::try_new(self.runtime, payload)
                .map(StableOwner::from)
                .map(ReaderChild::Qr),
            ChildIntent::Qr,
        );
    }
}

impl EpubSession {
    pub(super) fn push_definition(&self, viewer: super::definition_owned::DefinitionOwner) {
        let app = crate::app::app().expect("application initialized");
        app.input.borrow_mut().reset();
        app.navigation
            .queue(Transition::Push(Owner::Definition(viewer)));
    }

    pub(in crate::app) unsafe fn launch_plain_definition(
        &self,
        title: crate::app::abi::Text,
        length: u32,
        fill: super::selection_physical::DefinitionFill,
        context: *mut core::ffi::c_void,
    ) -> bool {
        let Some(viewer) = (unsafe {
            super::definition_owned::DefinitionOwner::try_plain(
                self.runtime,
                &self.leaves.child_selection_physical.definition,
                title,
                length,
                fill,
                context,
            )
        }) else {
            return false;
        };
        self.push_definition(viewer);
        true
    }
}

impl EpubSession {
    pub(in crate::app::epub) fn launch_owned_footnote(
        &self,
        page: super::super::page_owner::Page,
        margins: [i32; 2],
        reopen_menu: bool,
    ) -> bool {
        let Some(child) = super::selection_owned::Footnote::try_new(self.runtime, page, margins)
        else {
            return false;
        };
        self.push_owned_child(
            Some(ReaderChild::Footnote(child)),
            ChildIntent::Footnote { reopen_menu },
        );
        true
    }
    pub(in crate::app::epub) fn launch_owned_lookup(
        &self,
        page: super::super::page_owner::Page,
        margins: [i32; 2],
        initial: crate::app::abi::Text,
        restore: Option<[u16; 2]>,
    ) -> bool {
        let Some(child) = super::selection_owned::Lookup::try_new(
            self.runtime,
            page,
            margins,
            self.settings(true).font,
            &self.leaves.child_selection_physical,
            initial,
        ) else {
            return false;
        };
        self.push_owned_child(
            Some(ReaderChild::Lookup(child)),
            ChildIntent::Dictionary(restore),
        );
        true
    }
}
