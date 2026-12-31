use super::{abi, state::Overlay, EpubSession, ResourceAccess};
use core::mem::MaybeUninit;
use xp_ui::{
    model::{Input, BACK},
    reader::{input::Query, menu_parent::Action, render::Command},
    scene::Refresh,
};

impl EpubSession {
    fn overlay_popup_active(&self) -> bool {
        self.loop_overlay_popup()
            .is_some_and(|popup| unsafe { (self.leaves.popup_active)(popup.as_ptr()) != 0 })
    }

    pub(super) fn dismiss_overlay_popup(&self) {
        if let Some(popup) = self.loop_overlay_popup() {
            unsafe { (self.leaves.popup_dismiss)(popup.as_ptr()) };
        }
    }

    pub(super) fn overlay_popup_changed(&self) {
        if self.overlay_popup_active() {
            self.paint_overlay_popup();
            return;
        }
        let access = self.lock_resources();
        if self.settle_and_replace_toolbar(&access, false) {
            return;
        }
        if self.model(|state| state.page_stored) {
            unsafe { (self.leaves.render_restore_bw)(0) };
            let stored = self.render_operation(&access, Command::StoreBw) != 0;
            self.model(|state| state.page_stored = stored);
            self.render_overlay(&access);
            self.push_overlay_refresh(&access);
        } else {
            self.request_update();
        }
    }

    pub(super) fn redraw_overlay(&self) {
        let access = self.lock_resources();
        if self.settle_and_replace_toolbar(&access, false) {
            return;
        }
        self.render_overlay(&access);
        self.push_overlay_refresh(&access);
    }

    pub(super) fn dismiss_overlay_panel(&self) {
        self.model(|state| state.overlay = Overlay::Toolbar);
        if self.model(|state| state.page_stored) {
            {
                let access = self.lock_resources();
                #[cfg(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    crust_shipping,
                    not(feature = "app-test")
                ))]
                if self.page_resources(&access).overlay_backing() {
                    drop(access);
                    self.redraw_overlay();
                    return;
                }
                self.settle_overlay_refresh(&access);
                unsafe { (self.leaves.render_restore_bw)(0) };
                let stored = self.render_operation(&access, Command::StoreBw) != 0;
                self.model(|state| state.page_stored = stored);
            }
            self.redraw_overlay();
        } else {
            self.request_update();
        }
    }

    pub(super) fn consume_rejected_input(&self) -> bool {
        if !self.model(|state| state.scene_gate.needs_input()) {
            return false;
        }
        let mut input = Input::default();
        // SAFETY: The loop samples the installed input owner outside the model
        // lock. The synchronous call borrows only this initialized output.
        unsafe { self.leaves.input_snapshot(&mut input) };
        let (failed, consume) = self.model(|state| state.scene_gate.consume(&input));
        if failed {
            self.request_update();
            self.cancel_rejected_input(&input);
        }
        consume
    }

    pub(super) fn cancel_rejected_input(&self, input: &Input) {
        if input.released & BACK != 0 {
            self.cancel_overlay();
        }
    }

    fn cancel_overlay(&self) {
        if self.model(|state| matches!(state.overlay, Overlay::Page))
            || self.loop_toolbar().is_none()
        {
            return;
        }
        if self.overlay_popup_active() {
            self.dismiss_overlay_popup();
            self.overlay_popup_changed();
        } else if self.model(|state| matches!(state.overlay, Overlay::Toolbar)) {
            self.close_overlay_to_page();
        } else {
            self.dismiss_overlay_panel();
        }
    }

    fn reset_home_input(&self) {
        if let Some(app) = super::super::app() {
            app.input.borrow_mut().reset();
        }
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            unsafe { (hooks.home_reset)(hooks.context) };
        }
    }

    pub(super) fn overlay_geometry(&self) -> abi::XpEpubGeometry {
        let mut value = MaybeUninit::uninit();
        unsafe {
            (self.leaves.render_geometry)(value.as_mut_ptr());
            value.assume_init()
        }
    }

    // Keep the cached input probe in the reader loop.
    #[cfg_attr(not(feature = "app-test"), inline(always))]
    pub(super) fn mapped_query(&self, query: Query) -> u32 {
        let services = self.input_services();
        unsafe { services.read.expect("mapped input query")(services.context, query as u8) }
    }

    fn overlay_toc(&self, access: &ResourceAccess<'_>) -> i32 {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            return unsafe { (hooks.current_toc)(hooks.context) };
        }
        self.current_toc_index(access)
    }

    pub(super) fn build_more_actions(&self) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            if let Some(build) = hooks.build_more {
                unsafe { build(hooks.context) };
                return true;
            }
        }
        let footnotes = {
            let access = self.lock_resources();
            if self.model(|state| state.scene_gate.failed) {
                return false;
            }
            self.metadata_footnotes(&access) != 0
        };
        let bookmarks = self.loop_bookmark_count() != 0;
        let clippings = self.clipping_count() != 0;
        let (mut actions, count) = self.more_menu_items(footnotes, bookmarks, clippings);
        let mut retained = 0;
        for index in 0..count {
            let action = actions[index];
            if action != Action::Chapter as u8 && action != Action::Text as u8 {
                actions[retained] = action;
                retained += 1;
            }
        }
        let access = self.lock_resources();
        if self.model(|state| state.scene_gate.failed) {
            return false;
        }
        self.set_more_actions(&access, actions, retained as u8);
        true
    }

    fn more_menu_items(
        &self,
        footnotes: bool,
        bookmarks: bool,
        clippings: bool,
    ) -> ([u8; 19], usize) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            let mut actions = [0; 19];
            let count = unsafe {
                (hooks.build_items)(
                    hooks.context,
                    u8::from(footnotes),
                    u8::from(bookmarks),
                    u8::from(clippings),
                    actions.as_mut_ptr(),
                )
            };
            assert!(count <= 19);
            return (actions, usize::from(count));
        }
        let items = self.reader_menu_items(footnotes, bookmarks, clippings);
        let mut actions = [0; 19];
        for (slot, action) in actions.iter_mut().zip(items.actions()) {
            *slot = *action as u8;
        }
        (actions, items.actions().len())
    }

    pub(super) fn open_overlay(&self, target: Overlay) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_input_hooks {
            self.model(|state| state.overlay = target);
            unsafe {
                (hooks.open)(hooks.context, target as u8);
            }
            return;
        }
        self.reset_home_input();
        let (previous, mut focus, mut index) =
            self.model(|state| (state.overlay, state.focused_tool, state.panel_index));
        let toolbar = if let Some(toolbar) = self.loop_toolbar() {
            toolbar
        } else {
            let Some(toolbar) = super::children::ToolbarSlot::open(self) else {
                self.request_update();
                return;
            };
            let access = self.lock_resources();
            if self.model(|state| state.scene_gate.failed) {
                toolbar.close(self);
                drop(access);
                self.request_update();
                return;
            }
            self.install_toolbar(&access, toolbar)
        };
        if matches!(previous, Overlay::Page) {
            toolbar.begin(self);
        }
        let cursor = self.mapped_query(Query::HasTouch) == 0;
        match target {
            Overlay::Toolbar => focus = 0,
            Overlay::Contents => {
                let access = self.lock_resources();
                if self.model(|state| state.scene_gate.failed) {
                    drop(access);
                    self.request_update();
                    return;
                }
                index = self.overlay_toc(&access);
                toolbar.reset(self, index, index);
            }
            Overlay::Text | Overlay::More => {
                index = 0;
                if matches!(target, Overlay::More) && !self.build_more_actions() {
                    self.request_update();
                    return;
                }
                toolbar.reset(self, 0, 0);
            }
            Overlay::Page => {}
        }
        // Publish and paint under the same render loan. A finishing page cannot
        // see the new toolbar and paint it before we capture the clean page.
        let access = self.lock_resources();
        self.model(|state| {
            state.overlay = target;
            state.focused_tool = focus;
            state.panel_index = index;
            state.panel_cursor = cursor;
            state.panel_dense = cursor;
            state.panel_hold_jumped = false;
        });
        if self.model(|state| state.facts.section.is_some() && !state.facts.frame_stale) {
            if self.settle_and_replace_toolbar(&access, matches!(previous, Overlay::Page)) {
                return;
            }
            if matches!(previous, Overlay::Page) {
                let stored = self.render_operation(&access, Command::StoreBw) != 0;
                self.model(|state| state.page_stored = stored);
            } else if self.model(|state| state.page_stored) {
                unsafe { (self.leaves.render_restore_bw)(0) };
                let stored = self.render_operation(&access, Command::StoreBw) != 0;
                self.model(|state| state.page_stored = stored);
            }
            self.render_overlay(&access);
            self.push_overlay_refresh(&access);
        } else {
            drop(access);
            self.request_update();
        }
    }

    pub(super) fn close_overlay_to_page(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_input_hooks {
            self.model(|state| state.overlay = Overlay::Page);
            unsafe {
                (hooks.close)(hooks.context);
            }
            return;
        }
        self.reset_home_input();
        self.model(|state| state.overlay = Overlay::Page);
        self.dismiss_overlay_popup();
        if self.loop_toolbar().is_some() {
            let access = self.lock_resources();
            // Cancellation still tears down a toolbar after its scene was rejected.
            let toolbar = self.take_toolbar(&access);
            if let Some(toolbar) = toolbar {
                toolbar.close(self);
            }
        }
        let geometry = self.overlay_geometry();
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            unsafe { (hooks.a4)(hooks.context, geometry.a4) };
        }
        if geometry.a4 != 0 {
            self.set_refresh_counter(1);
        }
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            unsafe { (hooks.xteink)(hooks.context, geometry.xteink_panel) };
        }
        if geometry.xteink_panel == 0 && self.model(|state| state.page_stored) {
            let access = self.lock_resources();
            self.settle_overlay_refresh(&access);
            unsafe { (self.leaves.render_restore_bw)(0) };
            self.model(|state| state.page_stored = false);
            self.render_operation(&access, Command::Display(Refresh::Fast));
        } else {
            {
                let access = self.lock_resources();
                self.discard_overlay_page(&access);
            }
            self.request_update();
        }
    }
}
