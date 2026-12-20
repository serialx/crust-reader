//! Rebuild the ordered schema on the loop task, then lend it to the renderer.
//! A repaint resamples values. A replay reads the already painted copies only.
use super::*;
use crate::app::settings::PaintedList;
use physical::{FieldRef, Loan, Schema};

pub(super) struct Bank {
    entries: Vec<Entry>,
    fixed_count: u16,
    pub about: Vec<about::About>,
    owner: Option<(Loan, Schema)>,
    // The loop may still inspect the projection while rendering. Only the
    // render task borrows these mutable copies until the next locked rebuild.
    pub paint: UnsafeCell<Paint>,
}

pub(super) struct Paint {
    pub list: PaintedList,
    #[cfg(feature = "display-uc8253")]
    pub preview: Vec<app::status_preview::Preview>,
    pub rows: Vec<list::DataRow>,
    number: [c_char; 32],
    ui_font: [c_char; 128],
}

impl Bank {
    pub unsafe fn init(p: *mut Self) {
        ptr::addr_of_mut!((*p).fixed_count).write(0);
        ptr::addr_of_mut!((*p).about).write(Vec::new());
        ptr::addr_of_mut!((*p).entries).write(Vec::new());
        ptr::addr_of_mut!((*p).owner).write(None);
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

    pub unsafe fn rebuild(&mut self, visit: &Visit, f: &Facts, host: &NativeHost) -> bool {
        let Some((loan, schema)) = Loan::open(visit.section == Section::Reader) else {
            return false;
        };
        let all = core::slice::from_raw_parts(schema.descriptors, schema.count);
        let device = Device {
            caps: f.caps | u8::from((crate::ble_runtime::svc().compiled_in)()) * 32,
            touch: f.touch,
            footnotes: f.footnotes,
            calibrate: f.calibration != 0,
        };
        self.clear();
        let mut count = 0;
        visit.project(all, &device, |_| count += 1);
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
        self.owner = Some((loan, schema));
        for &entry in &self.entries {
            let label = match entry {
                Entry::Setting(i) => self.field(i).name,
                Entry::Group(g) => group_label(g),
                Entry::Action(a) => *f.actions.add(a as usize),
                Entry::UiFont => STR_UI_FONT,
                Entry::RebuildLibrary => STR_LIBRARY_REBUILD,
                Entry::Calibrate => f.calibration,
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

    unsafe fn field(&self, i: usize) -> FieldRef {
        let schema = &self.owner.as_ref().unwrap().1;
        let mut field = *schema.fields.add(i);
        if (*schema.descriptors.add(i)).control == Control::LongPress {
            field.name = STR_PAGE_TURN_LONG_PRESS;
        }
        field
    }
    unsafe fn codes(&self, field: FieldRef) -> &[u8] {
        let schema = &self.owner.as_ref().unwrap().1;
        core::slice::from_raw_parts(
            schema.codes.add(field.code_offset.into()),
            field.count.into(),
        )
    }
    unsafe fn display(&self, field: FieldRef) -> u8 {
        let stored = *field.value;
        if field.code_offset == 0 {
            return stored;
        }
        self.codes(field)
            .iter()
            .position(|&v| v == stored)
            .map_or(u8::from(field.name == STR_LONG_PRESS_MENU), |i| i as u8)
    }
    pub unsafe fn set(&self, i: u16, v: u8) {
        if let Some(field) = self.setting(i) {
            *field.value = if field.code_offset == 0 {
                v
            } else {
                self.codes(field)[v as usize]
            };
        }
    }
    unsafe fn dictionary(&self, i: usize) -> *const c_char {
        let loan = &self.owner.as_ref().unwrap().0;
        (IO.folder)(loan.0, i - 1)
    }
    unsafe fn dictionary_value(&self, f: &Facts) -> (u8, usize) {
        let n = self.owner.as_ref().unwrap().1.dictionaries;
        let name = CStr::from_ptr(f.dictionary);
        let selected = (1..=n)
            .find(|&i| CStr::from_ptr(self.dictionary(i)) == name)
            .unwrap_or(0);
        (selected as u8, n + 1)
    }

    pub unsafe fn live(&self, i: u16, f: &Facts) -> Option<Row> {
        Some(match *self.entries.get(i as usize)? {
            Entry::Action(ACTION_PLUGINS) => Row::Plugins(*f.plugins != 0),
            Entry::Action(a) => Row::Action(a),
            Entry::Group(g) => Row::Group(g),
            Entry::RebuildLibrary => Row::RebuildLibrary,
            Entry::UiFont => Row::UiFont,
            Entry::Calibrate => Row::ReadOnly,
            Entry::Setting(j) => {
                let field = self.field(j);
                if field.name == STR_DICTIONARY {
                    let (v, n) = self.dictionary_value(f);
                    return Some(Row::Choice(Field::Dictionary, v, n));
                }
                if field.name == STR_TIME_TO_SLEEP {
                    return Some(Row::Interval);
                }
                if field.value.is_null() {
                    return Some(Row::ReadOnly);
                }
                let value = self.display(field);
                match field.kind {
                    0 => Row::Toggle(value),
                    1 => {
                        let which = if field.value == f.screen {
                            Field::SleepScreen
                        } else if field.value == f.resume {
                            Field::ResumeTimeout
                        } else if field.name == STR_UI_THEME {
                            Field::Theme
                        } else {
                            Field::Ordinary
                        };
                        Row::Choice(which, value, field.count.into())
                    }
                    3 => Row::Range {
                        value,
                        min: field.min,
                        max: field.max,
                        step: field.step,
                    },
                    _ => Row::ReadOnly,
                }
            }
        })
    }

    pub unsafe fn setting(&self, i: u16) -> Option<FieldRef> {
        let Entry::Setting(j) = *self.entries.get(i as usize)? else {
            return None;
        };
        Some(self.field(j))
    }
    pub fn calibration(&self, i: u16) -> bool {
        self.entries.get(i as usize) == Some(&Entry::Calibrate)
    }
    pub unsafe fn option(&self, i: u16, index: usize, host: &NativeHost) -> *const c_char {
        if let Some(field) = self.setting(i) {
            if field.name == STR_DICTIONARY {
                return if index == 0 {
                    host.translate(STR_NONE_OPT).as_ptr()
                } else {
                    self.dictionary(index)
                };
            }
            return host.translate(*field.labels.add(index)).as_ptr();
        }
        host.translate([STR_ENABLED, STR_DISABLED, STR_CANCEL][index])
            .as_ptr()
    }
    pub unsafe fn select_label(&self, i: i32) -> u16 {
        if let Some(Entry::Setting(j)) = self.entries.get(i as usize) {
            if self.field(*j).name != STR_TIME_TO_SLEEP {
                return STR_TOGGLE;
            }
        }
        STR_SELECT
    }

    pub unsafe fn sample(
        &self,
        paint: &mut Paint,
        host: &NativeHost,
        f: &Facts,
        section: Section,
        group: Group,
    ) {
        let tr = |id| host.translate(id).as_ptr();
        let title = if group == Group::Root {
            *f.titles.add(section as usize)
        } else {
            group_label(group)
        };
        paint.list.title = tr(title);
        for i in 0..paint.rows.len() {
            let mut row = paint.rows[i];
            row.toggle = 0;
            row.checked = 0;
            row.value = match self.entries[i] {
                Entry::Action(ACTION_PLUGINS) => tr(if *f.plugins != 0 {
                    STR_ENABLED
                } else {
                    STR_DISABLED
                }),
                Entry::UiFont if *f.ui_font == 0 => tr(STR_DEFAULT_VALUE),
                Entry::UiFont => {
                    ptr::copy_nonoverlapping(f.ui_font, paint.ui_font.as_mut_ptr(), 128);
                    paint.ui_font.as_ptr()
                }
                Entry::Setting(j) => {
                    let field = self.field(j);
                    if field.name == STR_DICTIONARY {
                        self.option(i as u16, self.dictionary_value(f).0.into(), host)
                    } else if field.value.is_null() {
                        ptr::null()
                    } else {
                        let value = self.display(field);
                        match field.kind {
                            0 | 1
                                if field.kind == 0
                                    || (field.count == 2
                                        && *field.labels == STR_STATE_OFF
                                        && *field.labels.add(1) == STR_STATE_ON) =>
                            {
                                row.toggle = 1;
                                row.checked = u8::from(value != 0);
                                ptr::null()
                            }
                            1 if value < field.count => tr(*field.labels.add(value as usize)),
                            3 if field.name == STR_TIME_TO_SLEEP && value >= 31 => {
                                tr(STR_SLEEP_NEVER)
                            }
                            3 => {
                                let format = if field.name == STR_TIME_TO_SLEEP {
                                    tr(STR_SLEEP_TIMER_VALUE_FORMAT)
                                } else {
                                    c"%u".as_ptr()
                                };
                                (IO.number)(paint.number.as_mut_ptr(), format, value.into());
                                paint.number.as_ptr()
                            }
                            _ => ptr::null(),
                        }
                    }
                }
                _ => ptr::null(),
            };
            paint.rows[i] = row;
        }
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
