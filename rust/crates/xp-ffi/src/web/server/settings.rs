//! The device side of the web configuration routes. The rows come from the
//! table of all settings. OPDS and sync edits use their stores on the loop task.
use super::*;
use crate::app::web_services::tr;
use crate::{
    font_sd::catalog::{self, ChoiceView},
    settings::{
        folders::Folders,
        opds::device::{self as servers, with_store},
        sync::editor,
        table::record,
    },
};
#[cfg(not(crust_shipping))]
use config::FontChoicesStage;
use config::{Opds, Setting};
use settings_rows::Rows;
use xp_ui::settings::table::record::at;

#[cfg(not(crust_shipping))]
unsafe extern "C" {
    fn xp_web_config_log(p: *mut c_void, event: u32, n: usize, s: Span);
}
#[cfg(not(crust_shipping))]
unsafe fn rows<'a>(p: *mut c_void) -> &'a mut Rows {
    &mut *context(p).physical.cast()
}
#[cfg(not(crust_shipping))]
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
                rows(p).fonts(families.iter().map(|f| f.name()), choices.sizes)
            }
        },
        2..=4 => servers::xp_servers_count(),
        _ => 0,
    }
}
impl Rows {
    #[cfg(crust_shipping)]
    pub(in crate::web) fn choices(&mut self, request: &Request<'_, '_>) -> usize {
        let family = record().text(at::sdFontFamilyName, 32);
        // SAFETY: the session owns the registry on the loop task. No option
        // read or mutation can run until fonts has copied the names and sizes.
        unsafe {
            let mut choices = ChoiceView::EMPTY;
            choices.owner = device::font_owner(request.ptr());
            choices.family = family.as_ptr();
            choices.length = family.len();
            choices.prepare();
            let families = if choices.owner.is_null() {
                &[]
            } else {
                catalog::catalog(choices.owner).families()
            };
            self.fonts(families.iter().map(|f| f.name()), choices.sizes)
        }
    }
    pub(in crate::web) fn setting(&self, i: usize, read: bool, s: &mut Setting) {
        self.describe(i, read, tr, s);
        if !read {
            return;
        }
        if let Some(field) = self
            .row(i)
            .and_then(|row| sync_field(row.key.name().as_bytes()))
        {
            if s.kind == 3 {
                // SAFETY: this read-only pass quotes the value before any edit.
                s.text = Span::new(unsafe { editor::text(field) })
            } else {
                s.value = i32::from(editor::number(field))
            }
            s.has_value = true;
        }
    }
    pub(in crate::web) fn choice(&mut self, i: usize, j: usize) -> Span {
        self.option(i, j, tr)
    }
    pub(in crate::web) fn apply(&self, i: usize, value: i32, text: &[u8]) {
        let Some(row) = self.row(i) else { return };
        let Some(field) = sync_field(row.key.name().as_bytes()) else {
            self.set(i, value, text);
            return;
        };
        let v = value as u8;
        let v = match field {
            3 => xp_core::sync::credentials::server_type(v),
            7 => xp_core::sync::credentials::behavior(v),
            6 | 14 if (editor::number(field) != 0) == (v != 0) => return,
            _ => v,
        };
        editor::set(field, v, text);
        editor::save();
    }
}

pub(in crate::web) fn opds(i: usize, out: &mut Opds) -> bool {
    if i >= servers::xp_servers_count() {
        return false;
    }
    let field = |j| {
        let v = servers::xp_servers_field(i, j);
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
pub(in crate::web) fn put(i: i32, s: &Opds) -> bool {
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
    let saved = with_store(|store| {
        store.put_fields(usize::try_from(i).ok(), |j| {
            // SAFETY: the request keeps decoded fields alive through put_fields.
            // The store consumes the retained field at its own index before replacement.
            unsafe { fields[j].bytes() }
        })
    });
    i >= 0 || saved
}
pub(in crate::web) fn remove(i: usize) {
    with_store(|store| store.remove(i));
}

#[cfg(not(crust_shipping))]
mod host {
    use super::*;
    pub(super) unsafe extern "C" fn setting(
        p: *mut c_void,
        i: usize,
        read: bool,
        out: *mut Setting,
    ) {
        rows(p).setting(i, read, &mut *out)
    }
    pub(super) unsafe extern "C" fn option(p: *mut c_void, i: usize, j: usize) -> Span {
        rows(p).choice(i, j)
    }
    pub(super) unsafe extern "C" fn set(p: *mut c_void, i: usize, value: i32, text: Span) {
        rows(p).apply(i, value, text.bytes())
    }
    pub(super) unsafe extern "C" fn save(_: *mut c_void) {
        crate::settings::save::save();
    }
    pub(super) unsafe extern "C" fn opds(_: *mut c_void, i: usize, out: *mut Opds) -> bool {
        super::opds(i, &mut *out)
    }
    pub(super) unsafe extern "C" fn put(_: *mut c_void, i: i32, s: *const Opds) -> bool {
        super::put(i, &*s)
    }
    pub(super) unsafe extern "C" fn remove(_: *mut c_void, i: usize) {
        super::remove(i)
    }
}

impl Context<'_> {
    pub(super) unsafe fn config(&mut self, route: u32) -> Result<()> {
        let mut rows = if route <= 1 {
            Some(Rows::new(Folders::scan().ok_or(())?))
        } else {
            None
        };
        #[cfg(crust_shipping)]
        config::route(
            self.route_request(),
            &device::asset(Page::Settings),
            rows.as_mut(),
            route,
        );
        #[cfg(not(crust_shipping))]
        {
            use host::*;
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
                opds: host::opds,
                put_opds: host::put,
                remove_opds: host::remove,
                page: device::asset(Page::Settings),
                diagnostic: xp_web_config_log,
            };
            config::xp_web_config(self.entry(), &config, route);
            if rows.is_some() {
                self.physical = ptr::null_mut();
            }
        }
        Ok(())
    }
}
