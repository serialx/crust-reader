//! settings.json, read into and written from the live settings object through
//! the table of all settings. The caller holds the store lock.
use super::{ble, wire, Bytes, JsonOps, JsonPath, JsonQuery, JsonWrite};
use crate::ble::Config;
use core::ffi::CStr;
use crust_app::settings::{
    settings_labels,
    store::{
        codec::{self, Query, Value},
        labels::Message,
        schema::{fact, Board},
        values::{Field, Get, Read, Write},
        Key,
    },
};
use xp_core::i18n;
use xp_ui::settings::table::record::{at, Record};

pub(crate) fn label(message: Message) -> u16 {
    use xp_core::i18n::ids;
    const IDS: &[u16] = &settings_labels!(ids);
    IDS[message as usize]
}

#[cfg(crust_shipping)]
use crate::plugin::scan;
#[cfg(not(crust_shipping))]
#[path = "../../../../../test/plugin_policy/scan/store.rs"]
mod scan;

#[repr(C)]
struct Probes {
    present: [bool; fact::NATIVE as usize],
}

unsafe extern "C" {
    safe fn xp_settings_record() -> *mut u8;
    safe fn xp_settings_board() -> Probes;
}

/// The process-wide settings object.
pub(crate) fn record() -> Record {
    // SAFETY: C++ returns the first field of a static object. It checks the
    // offsets of the record against xp_settings_table.h.
    unsafe { Record::new(xp_settings_record()) }
}

// The web request still uses ordinary loads and stores on the loop task.
// The schema, including each slot's capacity, is shared with the document.
pub(crate) struct Web(pub Record);
impl Get for Web {
    fn get(&self, field: Field) -> u8 {
        self.0.get(field.start() as u16)
    }
}
impl Read for Web {
    fn text(&self, field: Field) -> &[u8] {
        self.0.text(field.start() as u16, field.len() as u8)
    }
}
impl Write for Web {
    fn set(&mut self, field: Field, value: u8) {
        self.0.set(field.start() as u16, value)
    }
    fn put_text(&mut self, field: Field, value: &[u8]) {
        self.0
            .put_text(field.start() as u16, field.len() as u8, value)
    }
}

#[inline(never)]
fn checked_fields() -> *mut u8 {
    let p = xp_settings_record();
    assert!(p.addr() % 4 == 1, "misaligned settings");
    p
}

/// Lend the published fields without creating a reference to the complete
/// object. Padding and the radio region belong to the native owner.
#[inline(always)]
pub(crate) fn live() -> crust_app::settings::Settings<'static> {
    published().0
}

#[inline(always)]
fn published() -> (
    crust_app::settings::Settings<'static>,
    *const crust_app::settings::store::radio::Radio,
) {
    use crust_app::settings::{store::values::at, Settings};
    let p = checked_fields();
    // SAFETY: the shells supply the permanent object. The header checks
    // every span. No radio reference is formed outside its save operation.
    unsafe {
        (
            Settings::new(
                &*p.cast(),
                &*p.add(at::keyboardLayouts.start()).cast(),
                &*p.add(at::quickResumeSleepScreen.start()).cast(),
            ),
            p.add(at::ble.start()).cast(),
        )
    }
}

pub(crate) fn screen_board(dictionaries: bool, action: u8) -> Board {
    Board::sample(xp_settings_board().present, action, dictionaries)
}

/// What the board has at this moment. `dictionaries` is true when the card has one.
pub(crate) fn board(dictionaries: bool) -> Board {
    let action = record().get(at::slideSwitchAction);
    screen_board(dictionaries, action)
}

fn key(key: Key) -> &'static CStr {
    CStr::from_bytes_with_nul(key.terminated()).expect("static settings key")
}

/// Write every setting of this board.
#[inline(never)]
pub(super) unsafe fn write(json: &JsonOps, span: wire::Span) {
    use crust_app::settings::store::values::at;
    let (r, radio) = published();
    let board = screen_board(false, live().get(at::slideSwitchAction));
    codec::write(&r, board, |k, value| match value {
        Value::Number(n) => json.root_put(key(k), JsonWrite::Number, n.into()),
        Value::Field(field) | Value::Name(field) => wire::name(json, key(k), &r, field, span),
        Value::Language(id) => {
            let code = i18n::language_code(id);
            let bytes = Bytes {
                data: code.as_ptr(),
                len: code.len(),
            };
            (json.put)(
                json.ctx,
                &JsonPath::root(key(k)),
                JsonWrite::String as u32,
                0,
                bytes,
            );
        }
    });
    ble::xp_store_ble_write(&*radio, json);
}

/// Read settings.json. True when an old form was read, so that the file must be
/// written again.
/// # Safety
/// Only during exclusive startup, before the radio begins using the object.
/// The document and its scratch buffer belong to this call.
#[no_mangle]
pub unsafe extern "C" fn xp_settings_read(json: *const JsonOps) -> bool {
    let json = &*json;
    let (mut r, radio) = published();
    let mut resave = codec::read(
        &mut r,
        board(false),
        |k, query, default| {
            let q = match query {
                Query::Null => JsonQuery::Null,
                Query::IsInt => JsonQuery::IsInt,
                Query::Int => JsonQuery::Int,
                Query::IsU8 => JsonQuery::IsU8,
                Query::U8 => JsonQuery::U8,
                Query::IsU16 => JsonQuery::IsU16,
                Query::U16 => JsonQuery::U16,
                Query::IsString => JsonQuery::IsString,
            };
            json.root_num(key(k), q, default)
        },
        |settings, field, k| {
            // The parsed span belongs to this lookup. Copy into the
            // destination before the next lookup reuses its storage.
            let span = json.root_text(key(k));
            let bytes = if span.len == 0 {
                &[]
            } else {
                core::slice::from_raw_parts(span.data, span.len)
            };
            settings.put_text(field, bytes)
        },
        |k| crate::i18n::xp_i18n_language_from_code(json.root_text(key(k)).data.cast()),
        scan::installed,
    );
    resave |= !ble::xp_store_ble_read(&mut *radio.cast_mut().cast::<Config>(), json);
    resave
}

/// Write settings.json for the native callers.
/// # Safety
/// `json` is an open wire output. `span` grows its sink by the requested
/// length, returning a writable tail until the next append or null on failure.
#[no_mangle]
pub unsafe extern "C" fn xp_settings_write(json: *const JsonOps, span: wire::Span) {
    write(&*json, span);
}
