//! The device side of the web configuration routes. The rows come from the
//! table of all settings. OPDS and sync edits use their stores on the loop task.
use super::*;
use crate::app::web_services::tr;
use crate::{
    font_sd::catalog::{self, ChoiceView},
    settings::{
        folders::Folders,
        opds::device::{with_store, XP_OPDS_STORAGE as OPDS},
        sync::editor,
        table::record,
    },
};
use config::{FontChoicesStage, Opds, Setting};
use settings_rows::Rows;
use xp_ui::settings::table::{record::at, TABLE};

unsafe extern "C" {
    fn xp_web_config_log(p: *mut c_void, event: u32, n: usize, s: Span);
}
unsafe fn rows<'a>(p: *mut c_void) -> &'a mut Rows {
    &mut *context(p).physical.cast()
}
unsafe extern "C" fn count(
    p: *mut c_void,
    route: u32,
    stage: FontChoicesStage,
    choices: *mut ChoiceView,
) -> usize {
    match route {
        0 | 1 => match stage {
            FontChoicesStage::Borrow => {
                let family = record().text(at::sdFontFamilyName, 32);
                (*choices).owner = device::font_owner(p);
                (*choices).family = family.as_ptr();
                (*choices).length = family.len();
                0
            }
            FontChoicesStage::Copy => {
                let choices = &*choices;
                let families = if choices.owner.is_null() {
                    &[]
                } else {
                    catalog::catalog(choices.owner).families()
                };
                // Without memory for the names, show nothing and change nothing.
                if rows(p).fonts(families.iter().map(|f| f.name()), choices.sizes) {
                    TABLE.len()
                } else {
                    0
                }
            }
        },
        2..=4 => (OPDS.count)(),
        _ => 0,
    }
}
fn sync_field(key: &[u8]) -> Option<u32> {
    Some(match key {
        b"koUsername" => 0,
        b"koPassword" => 1,
        b"koServerUrl" => 2,
        b"koServerType" => 3,
        b"koMatchMethod" => 4,
        b"koSendMetadata" => 5,
        b"koSyncClippings" => 6,
        b"koSyncBehavior" => 7,
        b"koHeader1Name" => 8,
        b"koHeader1Value" => 9,
        b"koHeader2Name" => 10,
        b"koHeader2Value" => 11,
        b"koSyncOnSleep" => 14,
        _ => return None,
    })
}
unsafe extern "C" fn setting(p: *mut c_void, i: usize, read: bool, out: *mut Setting) {
    let s = &mut *out;
    rows(p).describe(i, read, tr, s);
    if !read {
        return;
    }
    if let Some(field) = sync_field(s.key.bytes()) {
        if s.kind == 3 {
            s.text = Span::new(editor::text(field))
        } else {
            s.value = i32::from(editor::number(field))
        }
        s.has_value = true;
    }
}
unsafe extern "C" fn option(p: *mut c_void, i: usize, j: usize) -> Span {
    rows(p).option(i, j, tr)
}
unsafe extern "C" fn set(p: *mut c_void, i: usize, value: i32, text: Span) {
    let rows = rows(p);
    let Some(row) = rows.row(i) else { return };
    let Some(field) = sync_field(row.key.to_bytes()) else {
        rows.set(i, value, text.bytes());
        return;
    };
    let v = value as u8;
    let v = match field {
        3 => crate::sync::xp_sync_server_type(v),
        7 => crate::sync::xp_sync_behavior(v),
        6 | 14 if (editor::number(field) != 0) == (v != 0) => return,
        _ => v,
    };
    editor::set(field, v, text.bytes());
    editor::save();
}
unsafe extern "C" fn save(_: *mut c_void) {
    crate::settings::save::save();
}
unsafe extern "C" fn opds(_: *mut c_void, i: usize, out: *mut Opds) -> bool {
    if i >= (OPDS.count)() {
        return false;
    }
    let field = |j| {
        let v = (OPDS.field)(i, j);
        Span {
            data: v.data,
            len: v.len,
        }
    };
    *out = Opds {
        name: field(0),
        url: field(1),
        username: field(2),
        password: field(3),
        headers: [
            config::Header {
                name: field(4),
                value: field(5),
            },
            config::Header {
                name: field(6),
                value: field(7),
            },
        ],
    };
    true
}
unsafe extern "C" fn put(_: *mut c_void, i: i32, s: *const Opds) -> bool {
    let s = &*s;
    let fields = [
        s.name,
        s.url,
        s.username,
        s.password,
        s.headers[0].name,
        s.headers[0].value,
        s.headers[1].name,
        s.headers[1].value,
    ];
    let saved =
        with_store(|store| store.put_fields(usize::try_from(i).ok(), |j| fields[j].bytes()));
    i >= 0 || saved
}
unsafe extern "C" fn remove(_: *mut c_void, i: usize) {
    with_store(|store| store.remove(i));
}

impl Context<'_> {
    pub(super) unsafe fn config(&mut self, route: u32) -> Result<()> {
        let mut rows = if route <= 1 {
            Some(Rows::new(Folders::scan().ok_or(())?))
        } else {
            None
        };
        if let Some(rows) = &mut rows {
            self.physical = ptr::from_mut(rows).cast();
        }
        let config = config::Config {
            files: &FILES,
            count,
            setting,
            option,
            set_setting: set,
            save_settings: save,
            opds,
            put_opds: put,
            remove_opds: remove,
            page: device::asset(9),
            diagnostic: xp_web_config_log,
        };
        config::xp_web_config(self.ptr(), &config, route);
        if rows.is_some() {
            self.physical = ptr::null_mut();
        }
        Ok(())
    }
}
