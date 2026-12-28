//! Fixed child rows use the section's popup, input gate and published row bank.
//! The loop owns edits. The renderer samples only live values and never writes
//! a setting. Popup choices refer to the selected row until dismissal.
use super::*;
use xp_ui::settings::{menu::*, state};

#[repr(C)]
struct Languages {
    languages: *const u8,
    count: u8,
    current: u8,
}
extern "C" {
    fn xp_settings_languages(out: *mut Languages);
    fn xp_settings_apply_language(value: u8);
}
const GESTURE_FIELDS: [Setting; 3] = [
    at::homeButtonTapAction,
    at::homeButtonDoubleTapAction,
    at::homeButtonLongPressAction,
];
const STATUS_FIELDS: [Setting; 8] = [
    at::statusBarChapterPageCount,
    at::statusBarBookProgressPercentage,
    at::statusBarProgressBar,
    at::statusBarProgressBarThickness,
    at::statusBarTitle,
    at::statusBarBattery,
    at::xtcStatusBarMode,
    at::statusBarClock,
];
fn languages() -> Languages {
    unsafe {
        let mut out = MaybeUninit::uninit();
        xp_settings_languages(out.as_mut_ptr());
        out.assume_init()
    }
}

impl Editor {
    // Out of line so that enter_menu keeps its registers and its stack frame.
    #[inline(never)]
    fn select_row(&self, row: usize, count: usize) {
        self.model.with(|m| m.select(row as i32, count as u16));
    }

    #[inline(never)]
    pub(super) unsafe fn enter_menu(&self, menu: Menu) -> bool {
        let bank = &mut *self.bank.get();
        let count = match menu {
            Menu::Home => GESTURES.len(),
            Menu::Status => {
                7 + usize::from(
                    screen_board(false, live().get(at::slideSwitchAction)).has(fact::CLOCK),
                )
            }
            Menu::Language => usize::from(languages().count),
            Menu::About => return super::about::enter(self, bank),
        };
        let Some(rows) = bank.fixed(count) else {
            return false;
        };
        let tr = |id| self.host().translate(id).as_ptr();
        match menu {
            Menu::Language => {
                let f = languages();
                for (i, row) in rows.iter_mut().enumerate() {
                    let lang = *f.languages.add(i);
                    row.label = xp_core::i18n::language_name(lang);
                    if lang == f.current {
                        row.value = tr(STR_SELECTED);
                        self.select_row(i, count);
                    }
                }
            }
            Menu::Status => {
                // Normalize even the hidden clock row. This alone does not save.
                for (i, field) in STATUS_FIELDS.into_iter().enumerate() {
                    live().set(field, state::status_value(i as u8, live().get(field)));
                }
                for (row, id) in rows.iter_mut().zip(STATUS_ROWS) {
                    row.label = tr(id)
                }
            }
            Menu::Home => {
                for (row, id) in rows.iter_mut().zip(GESTURES) {
                    row.label = tr(id)
                }
            }
            Menu::About => unreachable!(),
        }
        #[cfg(feature = "display-uc8253")]
        if menu == Menu::Status {
            let paint = bank.paint.get_mut();
            if paint.preview.try_reserve_exact(1).is_err() {
                return false;
            }
            paint.preview.push(Default::default());
            paint.list.preview = paint.preview.as_mut_ptr();
        }
        let list = &mut bank.paint.get_mut().list;
        list.title = tr(match menu {
            Menu::Language => STR_LANGUAGE,
            Menu::Status => STR_CUSTOMISE_STATUS_BAR,
            Menu::Home => STR_HOME_BUTTON,
            Menu::About => unreachable!(),
        });
        true
    }

    pub(super) unsafe fn sample_menu(&self, menu: Menu, paint: &mut rows::Paint) {
        let tr = |id| self.host().translate(id).as_ptr();
        match menu {
            Menu::Home => {
                for (row, field) in paint.rows.iter_mut().zip(GESTURE_FIELDS) {
                    row.value = tr(ACTIONS[home_index(live().get(field))]);
                }
            }
            Menu::Status => {
                for (i, (row, field)) in paint.rows.iter_mut().zip(STATUS_FIELDS).enumerate() {
                    let value = live().get(field);
                    if let Some(options) = status_options(i as u8) {
                        row.value = tr(options[usize::from(state::status_value(i as u8, value))]);
                    } else {
                        row.toggle = 1;
                        row.checked = u8::from(value != 0);
                    }
                }
            }
            Menu::About | Menu::Language => {}
        }
    }

    #[inline(never)]
    pub(super) unsafe fn activate_menu(&self, menu: Menu, index: usize) {
        let (title, options, current): (u16, &[u16], usize) = match menu {
            Menu::About => return,
            Menu::Language => {
                let f = languages();
                let lang = *f.languages.add(index);
                {
                    let _guard = self.app.render_lock();
                    if !self.model.with(|m| m.accepts(index as u16)) {
                        self.app.request(false);
                        return;
                    }
                    xp_settings_apply_language(xp_core::i18n::select_language(f.current, lang));
                }
                live().set(at::language, lang);
                crate::settings::save::save();
                return self.back();
            }
            Menu::Home => {
                self.app.input.borrow_mut().reset();
                (
                    GESTURES[index],
                    &ACTIONS,
                    home_index(live().get(GESTURE_FIELDS[index])),
                )
            }
            Menu::Status => {
                let field = STATUS_FIELDS[index];
                let edit = state::menu_edit(STATUS_BAR, index as i32, live().get(field));
                if edit.kind == SAVE_VALUE {
                    live().set(field, edit.value as u8);
                    crate::settings::save::save();
                    return self.app.request(false);
                }
                let Some(labels) = status_options(index as u8) else {
                    return;
                };
                (STATUS_ROWS[index], labels, edit.value as usize)
            }
        };
        self.show(title, 0, options.len(), current as i32, |i| {
            self.host().translate(options[i]).as_ptr()
        });
    }
    pub(super) unsafe fn choose_menu(&self, menu: Menu, choice: i32) {
        let index = self.model.with(|m| m.state.selected) as usize;
        let field = match menu {
            Menu::Home if (choice as usize) < ACTIONS.len() => GESTURE_FIELDS.get(index),
            Menu::Status if (0..3).contains(&choice) => STATUS_FIELDS.get(index),
            _ => None,
        };
        if let Some(&field) = field {
            live().set(field, choice as u8);
            crate::settings::save::save();
        }
    }
}

#[cfg(feature = "ui-oracle")]
#[no_mangle]
pub extern "C" fn xp_app_oracle_home_button() -> bool {
    let Some(app) = app::app() else { return false };
    let Some(owner) = create(app, SECTION_CONTROLS, Group::Root, Some(Menu::Home)) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation.replace(owner, app);
    true
}
