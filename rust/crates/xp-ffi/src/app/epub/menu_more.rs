use super::{
    app_abi,
    settings::{label_at, LabelSource, Labels},
    state::{Notice, Overlay, PopupIntent, TimedNotice},
    EpubSession,
};
use core::{ffi::c_void, mem::MaybeUninit};
use xp_core::i18n::ids;
use xp_ui::{
    reader::{menu_parent::Action, render::Command},
    scene::Refresh,
};

const ORIENTATIONS: [u16; 4] = [
    ids::STR_PORTRAIT,
    ids::STR_LANDSCAPE_CW,
    ids::STR_ORIENTATION_INVERTED,
    ids::STR_LANDSCAPE_CCW,
];

unsafe extern "C" fn menu_choice(context: *mut c_void, index: i32) {
    (&*context.cast::<EpubSession>()).choose_menu_option(index);
}

impl EpubSession {
    fn show_menu_choices(
        &self,
        intent: PopupIntent,
        title: u16,
        selected: i32,
        labels: Labels<'_>,
    ) {
        let count = match labels {
            Labels::Sizes(rows) => rows.len(),
            Labels::Translated(rows) => rows.len(),
            Labels::Borrowed(rows) => rows.len(),
        };
        {
            let access = self.lock_resources();
            if self.model(|state| state.scene_gate.failed) {
                drop(access);
                self.request_update();
                return;
            }
            let Some(popup) = self.overlay_popup(&access) else {
                return;
            };
            let show = || {
                let mut source = LabelSource {
                    owner: self,
                    labels,
                };
                self.model(|state| state.popup = intent);
                unsafe {
                    (self.leaves.popup_show)(
                        popup.as_ptr(),
                        self.resources.translate(title),
                        app_abi::Text::from_bytes(&b"\0"[..0]),
                        count as u32,
                        selected,
                        label_at,
                        (&mut source as *mut LabelSource<'_>).cast(),
                        menu_choice,
                        (self as *const Self).cast_mut().cast(),
                    );
                    self.set_font_sizes(&access, Default::default());
                }
            };
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                target_os = "none",
                not(feature = "app-test")
            ))]
            if self.page_resources(&access).overlay_backing() {
                unsafe { self.replace_toolbar(&access, false, show) };
                return;
            }
            show();
        }
        self.paint_overlay_popup();
    }

    pub(super) fn choose_menu_option(&self, index: i32) {
        match self.model(|state| state.popup) {
            PopupIntent::Orientation => {
                if index == i32::from(self.settings(false).orientation) {
                    return;
                }
                self.apply_orientation(index as u8);
                {
                    let access = self.lock_resources();
                    self.discard_overlay_page(&access);
                }
                self.request_update();
            }
            PopupIntent::AutoTurn => {
                self.model(|state| state.auto_option = index as u8);
                self.toggle_auto_page_turn(index as u8);
            }
            _ => {}
        }
    }

    fn toggle_menu_bluetooth(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.bluetooth)(hooks.context) };
            return;
        }
        let enabled = self.settings(false).ble_enabled == 0;
        unsafe {
            (self.leaves.settings_ble_enabled)(u8::from(enabled));
            if !enabled {
                self.leaves.radio_switch_off();
            }
            self.save_settings();
            if enabled {
                self.leaves.radio_request_connect();
            }
        }
    }

    fn toggle_menu_frontlight(&self) {
        let on = unsafe { self.runtime.frontlight_state() == 0 };
        unsafe { self.runtime.frontlight_set(u8::from(on)) };
        let mut settings = MaybeUninit::<app_abi::Settings>::uninit();
        unsafe { (self.runtime.loop_settings)(settings.as_mut_ptr()) };
        let mut settings = unsafe { settings.assume_init() };
        settings.frontlight_on = u8::from(on);
        unsafe { self.runtime.save_settings(&settings) };
        let access = self.lock_resources();
        self.render_overlay(&access);
        self.render_operation(&access, Command::Display(Refresh::Fast));
    }

    pub(super) fn activate_more_row(&self, row: i32) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_input_hooks {
            unsafe {
                (hooks.more)(hooks.context, row);
            }
            return;
        }
        let Some(action) = self.loop_more_action(row) else {
            return;
        };
        {
            let access = self.lock_resources();
            if self.model(|state| state.scene_gate.failed) {
                drop(access);
                self.request_update();
                return;
            }
            let replace = false;
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                target_os = "none",
                not(feature = "app-test")
            ))]
            let replace = replace
                || (self.page_resources(&access).overlay_backing()
                    && [
                        Action::Orientation as u8,
                        Action::Auto as u8,
                        Action::Bluetooth as u8,
                    ]
                    .contains(&action));
            if !replace {
                self.settle_overlay_refresh(&access);
            }
        }
        match action {
            x if x == Action::Orientation as u8 => {
                let selected = usize::from(self.settings(false).orientation) % ORIENTATIONS.len();
                self.show_menu_choices(
                    PopupIntent::Orientation,
                    ids::STR_ORIENTATION,
                    selected as i32,
                    Labels::Translated(&ORIENTATIONS),
                );
                return;
            }
            x if x == Action::Auto as u8 => {
                let labels = [
                    unsafe { self.resources.translate(ids::STR_STATE_OFF) },
                    app_abi::Text::from_bytes(b"1"),
                    app_abi::Text::from_bytes(b"3"),
                    app_abi::Text::from_bytes(b"6"),
                    app_abi::Text::from_bytes(b"12"),
                ];
                self.show_menu_choices(
                    PopupIntent::AutoTurn,
                    ids::STR_AUTO_TURN_PAGES_PER_MIN,
                    self.model(|state| i32::from(state.auto_option)),
                    Labels::Borrowed(&labels),
                );
                return;
            }
            x if x == Action::Bluetooth as u8 => {
                self.toggle_menu_bluetooth();
                let access = self.lock_resources();
                #[cfg(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    target_os = "none",
                    not(feature = "app-test")
                ))]
                if unsafe { self.replace_toolbar(&access, false, || {}) } {
                    return;
                }
                self.render_overlay(&access);
                self.push_overlay_refresh(&access);
                return;
            }
            x if x == Action::Night as u8 => {
                unsafe {
                    (self.leaves.settings_inversion)(u8::from(
                        self.settings(false).screen_inverted == 0,
                    ));
                    self.save_settings();
                }
                {
                    let access = self.lock_resources();
                    self.discard_overlay_page(&access);
                }
                self.request_update();
                return;
            }
            x if x == Action::Frontlight as u8 => {
                self.toggle_menu_frontlight();
                return;
            }
            _ => {}
        }
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        ))]
        let mut redraw_page = false;
        {
            let access = self.lock_resources();
            if self.model(|state| state.scene_gate.failed) {
                drop(access);
                self.request_update();
                return;
            }
            if action == Action::Percent as u8 && self.model(|state| state.page_stored) {
                self.settle_overlay_refresh(&access);
                #[cfg(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    target_os = "none",
                    not(feature = "app-test")
                ))]
                match unsafe { self.restore_toolbar_page(&access) } {
                    Ok(ready) => redraw_page = !ready,
                    Err(super::page_owner::LoadError::Memory) => {
                        self.model(|state| {
                            state.toolbar_retry = super::toolbar_bands::Pending::Percent
                        });
                        return;
                    }
                    Err(super::page_owner::LoadError::Source) => {
                        self.page_resources(&access).set_overlay_backing(false);
                        redraw_page = true;
                    }
                }
                #[cfg(not(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    target_os = "none",
                    not(feature = "app-test")
                )))]
                unsafe {
                    (self.leaves.render_restore_bw)(0)
                };
                self.model(|state| state.page_stored = false);
            } else {
                self.discard_overlay_page(&access);
            }
            self.model(|state| state.overlay = Overlay::Page);
        }
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        ))]
        if redraw_page {
            // The percent picker opens over the page. Complete its recovery after unlocking.
            unsafe { (self.leaves.child_selection_physical.wait_paint)() };
        }
        if action == Action::ToggleBookmark as u8 {
            self.add_bookmark();
            let since = unsafe { (self.runtime.now_ms)() };
            self.model(|state| {
                state.bookmark_notice = Some(TimedNotice {
                    message: if state.bookmark_removed {
                        Notice::BookmarkRemoved
                    } else {
                        Notice::BookmarkAdded
                    },
                    since,
                })
            });
            self.request_update();
            return;
        }
        self.confirm_reader_menu(i32::from(action), super::menu::MenuOrigin::Direct);
        if action != Action::Home as u8 && action != Action::DeleteCache as u8 {
            self.request_update();
        }
    }
}
