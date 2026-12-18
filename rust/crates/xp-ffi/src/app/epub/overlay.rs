use super::{abi, EpubSession, ResourceAccess};
use core::mem::MaybeUninit;
use xp_ui::{reader::render::Command, scene::Refresh};

impl EpubSession {
    pub(super) fn render_operation(&self, access: &ResourceAccess<'_>, command: Command) -> u32 {
        #[cfg(feature = "app-test")]
        if let Some(fixture) = self.legacy_pages.get() {
            use xp_ui::reader::render::{PhysicalRenderer, Renderer};
            let services = unsafe { &*(fixture.render_services)(self.native(access)) };
            return unsafe { PhysicalRenderer::new(services) }.execute(command);
        }
        use super::render_resources::physical::{Kind, Op, Physical};
        self.check_resources(access);
        let mut op = Op::new(Kind::Clear);
        op.kind = match command {
            Command::Clear(value) => {
                op.value = u32::from(value);
                Kind::Clear
            }
            Command::Display(mode) => {
                op.mode = mode as u8;
                Kind::Display
            }
            Command::DisplayAsync(mode) => {
                op.mode = mode as u8;
                Kind::DisplayAsync
            }
            Command::Cleanup => Kind::Cleanup,
            Command::StoreBw => Kind::StoreBw,
            _ => panic!("overlay physical operation"),
        } as u8;
        self.leaves.operation(&op)
    }

    pub(super) fn discard_overlay_page(&self, access: &ResourceAccess<'_>) {
        self.check_resources(access);
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.settings_overrides {
            unsafe { (hook.discard)(hook.context) };
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.lifetime_overrides {
            unsafe { (hook.discard_overlay)(hook.context) };
            self.model(|state| state.page_stored = false);
            return;
        }
        if !self.model(|state| state.page_stored) {
            return;
        }
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        ))]
        if self.page_resources(access).overlay_backing() {
            self.page_resources(access).set_overlay_backing(false);
            self.model(|state| state.page_stored = false);
            return;
        }
        unsafe { (self.leaves.render_discard_bw)() };
        self.model(|state| state.page_stored = false);
    }

    pub(super) fn push_overlay_refresh(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_hooks {
            unsafe { (hooks.push)(hooks.context) };
            return;
        }
        use super::render_resources::physical::{Physical, Query};
        let asynchronous = self.leaves.query(Query::AsyncRefresh) != 0;
        self.render_operation(
            access,
            if asynchronous {
                Command::DisplayAsync(Refresh::Fast)
            } else {
                Command::Display(Refresh::Fast)
            },
        );
        if asynchronous {
            self.model(|state| state.refresh_pending = true);
        }
    }

    pub(super) fn settle_overlay_refresh(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.lifetime_overrides {
            unsafe { (hook.settle_overlay)(hook.context) };
            return;
        }
        if !self.model(|state| core::mem::take(&mut state.refresh_pending)) {
            return;
        }
        self.render_operation(access, Command::Cleanup);
    }

    pub(super) fn settle_and_replace_toolbar(
        &self,
        access: &ResourceAccess<'_>,
        opening: bool,
    ) -> bool {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        ))]
        unsafe {
            return self.replace_toolbar(access, opening, || {});
        }
        #[cfg(not(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        )))]
        {
            let _ = opening;
            self.settle_overlay_refresh(access);
            false
        }
    }

    pub(super) fn paint_overlay_popup(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_input_hooks {
            unsafe {
                (hooks.popup)(hooks.context);
            }
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.popup)(hooks.context) };
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.settings_overrides {
            unsafe { (hook.paint)(hook.context) };
            return;
        }
        let access = self.lock_resources();
        if self.settle_and_replace_toolbar(&access, false) {
            return;
        }
        let popup = self.overlay_popup(&access).expect("overlay popup");
        self.paint_popup_content(popup);
        self.push_overlay_refresh(&access);
    }

    pub(super) fn disable_fast_initial_refresh(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.lifetime_overrides {
            unsafe { (hook.disable_fast)(hook.context) };
            return;
        }
        self.set_refresh_counter(0);
    }

    pub(super) fn apply_initial_orientation(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.settings_overrides {
            unsafe { (hook.initial)(hook.context) };
            return;
        }
        let mut settings = MaybeUninit::<abi::XpEpubSettings>::uninit();
        unsafe { (self.leaves.settings_snapshot)(0, settings.as_mut_ptr()) };
        unsafe { (self.leaves.render_orientation)(settings.assume_init().orientation) };
    }
}
