use super::*;
use crate::app::settings::actions::sync_clock;
use crust_app::settings::clock::{sync_input, SyncInput, SyncResult};

impl Clock {
    pub(super) fn connected(&self) -> bool {
        unsafe { (self.app.epub.wifi_connected)() != 0 }
    }

    #[inline(never)]
    pub(super) fn sync_input(&self, input: Input) {
        let (mut x, mut y) = (0, 0);
        // A touch release alone may be a swipe. Use the mapped tap recognizer.
        let tapped = unsafe { (self.app.epub.input_screen_tap)(&mut x, &mut y) != 0 };
        let pending = self.model.with(|m| m.nav.state.selected == 0);
        match sync_input(
            pending,
            input.pressed & xp_ui::model::BACK != 0,
            tapped && x >= 0 && y >= 0,
        ) {
            SyncInput::Idle => {}
            SyncInput::Back => self.back(),
            SyncInput::Start => {
                // SAFETY: the loop task holds neither lock while waiting for paint.
                unsafe { (self.app.epub.child_selection_physical.wait_paint)() };
                let result = sync_clock(self.connected());
                let mut time = [0; 9];
                if result == SyncResult::Synced {
                    self.synced_time(&mut time);
                }
                self.model.with(|m| {
                    m.synced = time;
                    m.nav.select(result.row(), self.count);
                });
                self.app.request(false);
            }
        }
    }

    pub(super) fn disconnect(&self) {
        if !physical::disconnect() {
            return;
        }
        // SAFETY: the loop task owns teardown and keeps the app resources live through restart.
        unsafe {
            (self.app.runtime.delay_ms)(30);
            // Unlike Settings' Network child, manual sync restarts to Home.
            if (app::epub::manual_sync::XP_READER_SYNC.prepare_home)() {
                let r = self.app.resources;
                r.popup_draw(r.translate(STR_LOADING_POPUP));
                physical::xp_settings_restart();
            }
        }
    }
}
