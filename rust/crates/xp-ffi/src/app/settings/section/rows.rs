//! Rebuild the list of rows on the loop task, then lend it to the renderer.
//! A repaint resamples values. A replay reads the already painted copies only.
use super::*;
use crate::app::settings::PaintedList;
use crate::settings::folders::Folders;
use crate::settings::table::label;
use crust_app::settings::store::schema::{self as table, Board, Kind, TABLE};
use xp_ui::settings::section::rows::{Descriptor, ACTION_LABELS, TITLES};

// Convert the schema description at the boundary of the existing projection.
fn descriptor(row: &table::Row) -> Descriptor {
    let d = row.descriptor();
    let control = match d.control {
        table::Control::Other => Control::Other,
        table::Control::Power => Control::Power,
        table::Control::Front => Control::Front,
        table::Control::Side => Control::Side,
        table::Control::Touch => Control::Touch,
        table::Control::LongPress => Control::LongPress,
        table::Control::LongPressMenu => Control::LongPressMenu,
    };
    Descriptor {
        category: d.category,
        field: d.field,
        text: d.text,
        control,
        theme: d.theme,
    }
}

pub(super) struct Bank {
    entries: Vec<Entry>,
    fixed_count: u16,
    pub about: Vec<about::About>,
    // In the Reader section only.
    folders: Option<Folders>,
    board: Board,
    // The loop may still inspect the projection while rendering. Only the
    // render task borrows these mutable copies until the next locked rebuild.
    pub paint: UnsafeCell<Paint>,
}

pub(super) struct Paint {
    pub list: PaintedList,
    #[cfg(feature = "display-uc8253")]
    pub preview: Vec<app::status_preview::Preview>,
    pub rows: Vec<list::DataRow>,
    number: [u8; 32],
    ui_font: [u8; 128],
}

impl Bank {
    pub unsafe fn init(p: *mut Self) {
        ptr::addr_of_mut!((*p).fixed_count).write(0);
        ptr::addr_of_mut!((*p).about).write(Vec::new());
        ptr::addr_of_mut!((*p).entries).write(Vec::new());
        ptr::addr_of_mut!((*p).folders).write(None);
        ptr::addr_of_mut!((*p).board).write(Board::new(0, 0, false));
        let p = ptr::addr_of_mut!((*p).paint).cast::<Paint>();
        ptr::addr_of_mut!((*p).list).write_bytes(0, 1);
        #[cfg(feature = "display-uc8253")]
        ptr::addr_of_mut!((*p).preview).write(Vec::new());
        ptr::addr_of_mut!((*p).rows).write(Vec::new());
        ptr::addr_of_mut!((*p).number).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).ui_font).write_bytes(0, 1);
    }
    pub fn count(&self) -> u16 {
        self.fixed_count.max(self.entries.len() as u16)
    }
    pub fn fixed(&mut self, count: usize) -> Option<&mut [list::DataRow]> {
        let paint = self.paint.get_mut();
        paint.rows.try_reserve_exact(count).ok()?;
        paint.rows.resize(
            count,
            list::DataRow {
                enabled: 1,
                ..Default::default()
            },
        );
        self.fixed_count = count as u16;
        paint.list.count = self.fixed_count;
        paint.list.rows = paint.rows.as_ptr();
        Some(&mut paint.rows)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        let paint = self.paint.get_mut();
        paint.list.count = 0;
        paint.list.rows = ptr::null();
        paint.rows.clear();
    }

    pub unsafe fn rebuild(&mut self, visit: &Visit, host: &NativeHost) -> bool {
        let folders = if visit.section == Section::Reader {
            let Some(folders) = Folders::scan() else {
                return false;
            };
            Some(folders)
        } else {
            None
        };
        let board = screen_board(
            folders.as_ref().is_some_and(|f| f.count() != 0),
            live().get(at::slideSwitchAction),
        );
        let device = Device {
            caps: board.caps() | (u8::from((crate::ble_runtime::svc().compiled_in)()) * 32),
            touch: board.has(fact::TOUCH),
            calibrate: board.has(fact::EEGO_A4),
        };
        let all = TABLE
            .iter()
            .enumerate()
            .filter(|(_, row)| row.on_screens(board))
            .map(|(i, row)| (i, descriptor(row)));
        self.clear();
        let mut count = 0;
        visit.project(all.clone(), &device, |_| count += 1);
        if self.entries.try_reserve_exact(count).is_err() {
            return false;
        }
        visit.project(all, &device, |entry| self.entries.push(entry));
        if self
            .paint
            .get_mut()
            .rows
            .try_reserve_exact(self.entries.len())
            .is_err()
        {
            return false;
        }
        self.folders = folders;
        self.board = board;
        for entry in &self.entries {
            let label = match *entry {
                Entry::Setting(i) => name(&TABLE[i]),
                Entry::Group(g) => group_label(g),
                Entry::Action(a) => ACTION_LABELS[usize::from(a)],
                Entry::UiFont => STR_UI_FONT,
                Entry::RebuildLibrary => STR_LIBRARY_REBUILD,
                Entry::Calibrate => physical::facts().calibration[0],
            };
            self.paint.get_mut().rows.push(list::DataRow {
                label: host.translate(label).as_ptr(),
                enabled: 1,
                ..Default::default()
            });
        }
        let paint = self.paint.get_mut();
        paint.list.section = 1;
        paint.list.rows = paint.rows.as_ptr();
        paint.list.count = paint.rows.len() as u16;
        true
    }

    pub fn set(&self, i: u16, v: u8) {
        if let Some(&Entry::Setting(j)) = self.entries.get(i as usize) {
            live().set(TABLE[j].at, TABLE[j].store(self.board, v));
        }
    }
    fn dictionary_matcher() -> impl Fn(&CStr) -> bool {
        let saved = live();
        move |label| saved.matches(at::dictionaryName, label.to_bytes())
    }

    /// The value of the dictionary row and its number of choices.
    unsafe fn dictionary_value(&self, matches: impl Fn(&CStr) -> bool) -> (u8, usize) {
        let Some(folders) = &self.folders else {
            return (0, 1);
        };
        let selected = (0..folders.count())
            .find(|&i| matches(folders.name(i)))
            .map_or(0, |i| i + 1);
        (selected as u8, folders.count() + 1)
    }

    pub unsafe fn live(&self, i: u16) -> Option<Row> {
        Some(match *self.entries.get(i as usize)? {
            Entry::Action(ACTION_PLUGINS) => Row::Plugins(live().get(at::pluginsEnabled) != 0),
            Entry::Action(a) => Row::Action(a),
            Entry::Group(g) => Row::Group(g),
            Entry::RebuildLibrary => Row::RebuildLibrary,
            Entry::UiFont => Row::UiFont,
            Entry::Calibrate => Row::ReadOnly,
            Entry::Setting(j) => {
                let row = &TABLE[j];
                match row.kind {
                    Kind::Dictionary => {
                        let (v, n) = self.dictionary_value(Self::dictionary_matcher());
                        Row::Choice(Field::Dictionary, v, n)
                    }
                    Kind::Toggle => Row::Toggle(row.display(self.board, live().get(TABLE[j].at))),
                    Kind::Choice(_) | Kind::Theme(_) | Kind::Coded(_) => {
                        let which = match TABLE[j].at {
                            at::sleepScreen => Field::SleepScreen,
                            at::quickResumeSleepScreen => Field::ResumeTimeout,
                            at::uiTheme => Field::Theme,
                            _ => Field::Ordinary,
                        };
                        let value = row.display(self.board, live().get(TABLE[j].at));
                        Row::Choice(which, value, row.count(self.board).into())
                    }
                    Kind::Range(..) if TABLE[j].at == at::sleepTimeoutMinutes => Row::Interval,
                    Kind::Range(min, max, step) => Row::Range {
                        value: live().get(TABLE[j].at),
                        min,
                        max,
                        step,
                    },
                    _ => Row::ReadOnly,
                }
            }
        })
    }

    /// The setting of this row and its title.
    pub fn title(&self, i: u16) -> Option<u16> {
        self.setting(i).map(name)
    }
    fn setting(&self, i: u16) -> Option<&'static table::Row> {
        let Entry::Setting(j) = *self.entries.get(i as usize)? else {
            return None;
        };
        TABLE.get(j)
    }
    pub fn calibration(&self, i: u16) -> bool {
        self.entries.get(i as usize) == Some(&Entry::Calibrate)
    }
    pub unsafe fn option(&self, i: u16, index: usize, host: &NativeHost) -> *const c_char {
        let label = match self.setting(i) {
            Some(row) if matches!(row.kind, Kind::Dictionary) => {
                match (&self.folders, index.checked_sub(1)) {
                    (Some(folders), Some(i)) => return folders.name(i).as_ptr(),
                    _ => STR_NONE_OPT,
                }
            }
            Some(row) => row.label(self.board, index).map_or(STR_NONE_OPT, label),
            None => [STR_ENABLED, STR_DISABLED, STR_CANCEL][index],
        };
        host.translate(label).as_ptr()
    }
    pub fn select_label(&self, i: i32) -> u16 {
        match self.setting(i as u16) {
            Some(row) if row.at != at::sleepTimeoutMinutes => STR_TOGGLE,
            _ => STR_SELECT,
        }
    }

    pub unsafe fn sample(
        &self,
        paint: &mut Paint,
        host: &NativeHost,
        section: Section,
        group: Group,
    ) {
        let tr = |id| host.translate(id).as_ptr();
        let title = if group == Group::Root {
            TITLES[section as usize]
        } else {
            group_label(group)
        };
        paint.list.title = tr(title);
        for i in 0..paint.rows.len() {
            let mut row = paint.rows[i];
            row.toggle = 0;
            row.checked = 0;
            row.value = match self.entries[i] {
                Entry::Action(ACTION_PLUGINS) => tr(if live().get(at::pluginsEnabled) != 0 {
                    STR_ENABLED
                } else {
                    STR_DISABLED
                }),
                Entry::UiFont if live().is_empty(at::uiFontFamilyName) => tr(STR_DEFAULT_VALUE),
                Entry::UiFont => {
                    live().copy_name(at::uiFontFamilyName, &mut paint.ui_font);
                    paint.ui_font.as_ptr().cast()
                }
                Entry::Setting(j) => {
                    let setting = &TABLE[j];
                    let value = || setting.display(self.board, live().get(TABLE[j].at));
                    match setting.kind {
                        Kind::Dictionary => self.option(
                            i as u16,
                            self.dictionary_value(Self::dictionary_matcher()).0.into(),
                            host,
                        ),
                        _ if setting.is_switch() => {
                            row.toggle = 1;
                            row.checked = u8::from(value() != 0);
                            ptr::null()
                        }
                        Kind::Range(..) => {
                            let value = value();
                            let sleep = TABLE[j].at == at::sleepTimeoutMinutes;
                            if sleep && value >= 31 {
                                tr(STR_SLEEP_NEVER)
                            } else {
                                let format = if sleep {
                                    host.translate(STR_SLEEP_TIMER_VALUE_FORMAT)
                                } else {
                                    c"%u"
                                };
                                xp_ui::utility::owner::format_number(
                                    &mut paint.number,
                                    format.to_bytes(),
                                    i32::from(value),
                                );
                                paint.number.as_ptr().cast()
                            }
                        }
                        _ => setting
                            .label(self.board, value().into())
                            .map(label)
                            .map_or(ptr::null(), tr),
                    }
                }
                _ => ptr::null(),
            };
            paint.rows[i] = row;
        }
    }
}
/// Both button groups show the long press of the page buttons under its own title.
fn name(row: &'static table::Row) -> u16 {
    if row.control == table::Control::LongPress {
        STR_PAGE_TURN_LONG_PRESS
    } else {
        label(row.name)
    }
}
fn group_label(group: Group) -> u16 {
    match group {
        Group::Power => STR_POWER_BUTTON,
        Group::Front => STR_FRONT_BUTTONS,
        Group::Side => STR_SIDE_BUTTONS,
        Group::Touch => STR_TAPS_AND_GESTURES,
        Group::Root => STR_CAT_CONTROLS,
    }
}
