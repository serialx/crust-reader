//! The schema borrows the same native presentation labels as Settings.
//! OPDS and sync edits use the existing Rust stores on the loop task.
use super::*;
use crate::app::web_services::tr;
use crate::{
    dictionary::registry,
    font_sd::catalog::ChoiceView,
    settings::{
        opds::device::{with_store, XP_OPDS_STORAGE as OPDS},
        sync::editor,
    },
};
use config::{FontChoicesStage, Opds, Setting};
use core::mem::MaybeUninit;
use xp_core::i18n::ids::{STR_NONE_OPT, STR_NOTO_SANS};

unsafe extern "C" {
    fn xp_web_schema_new(io: *mut registry::Registry) -> *mut c_void;
    fn xp_web_schema_delete(schema: *mut c_void);
    fn xp_web_choices(choices: *mut ChoiceView);
    fn xp_web_schema_collect(
        schema: *mut c_void,
        choices: *const ChoiceView,
        noto: *const c_char,
        none: *const c_char,
    ) -> usize;
    fn xp_web_setting(
        schema: *mut c_void,
        i: usize,
        read: bool,
        out: *mut Setting,
        labels: *mut u16,
    );
    fn xp_web_option(schema: *mut c_void, i: usize, j: usize, label: *mut u16) -> Span;
    fn xp_web_set_setting(schema: *mut c_void, i: usize, value: i32, s: Span);
    fn xp_web_config_log(p: *mut c_void, event: u32, n: usize, s: Span);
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
                xp_web_choices(choices);
                0
            }
            FontChoicesStage::Copy => xp_web_schema_collect(
                context(p).physical,
                choices,
                tr(STR_NOTO_SANS),
                tr(STR_NONE_OPT),
            ),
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
    let mut ids = [0; 2];
    xp_web_setting(context(p).physical, i, read, out, ids.as_mut_ptr());
    (*out).name = Span::new(CStr::from_ptr(tr(ids[0])).to_bytes());
    if ids[1] != STR_NONE_OPT {
        (*out).category = Span::new(CStr::from_ptr(tr(ids[1])).to_bytes());
    }
    if !read {
        return;
    }
    let s = &mut *out;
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
    let mut id = 0;
    let value = xp_web_option(context(p).physical, i, j, &mut id);
    if value.data.is_null() {
        Span::new(CStr::from_ptr(tr(id)).to_bytes())
    } else {
        value
    }
}
unsafe extern "C" fn set(p: *mut c_void, i: usize, value: i32, text: Span) {
    let schema = context(p).physical;
    let mut s = MaybeUninit::uninit();
    xp_web_setting(schema, i, false, s.as_mut_ptr(), [0; 2].as_mut_ptr());
    let Some(field) = sync_field(s.assume_init().key.bytes()) else {
        xp_web_set_setting(schema, i, value, text);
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
        if route <= 1 {
            let mut io = MaybeUninit::uninit();
            self.physical = xp_web_schema_new(io.as_mut_ptr());
            if self.physical.is_null() {
                return Err(());
            }
            registry::xp_dictionary_registry(io.as_ptr(), ptr::null(), 0, true);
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
        if route <= 1 {
            xp_web_schema_delete(self.physical);
            self.physical = ptr::null_mut();
        }
        Ok(())
    }
}
