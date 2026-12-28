//! settings.json, read into and written from the live settings object through
//! the table of all settings. The caller holds the store lock.
use super::{ble, copy_field, wire, Bytes, JsonOps, JsonPath, JsonQuery, JsonWrite};
use crate::ble::Config;
use core::ffi::CStr;
use crust_app::settings::store::values::Field as Setting;
use xp_core::i18n;
use xp_ui::settings::table;
use xp_ui::settings::table::{
    fact,
    record::{at, At, Record},
    Board, Kind, LONG_PRESS_ACTIONS, POWER_ACTIONS, TABLE,
};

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

// The section still uses the legacy row descriptors. Check every field at
// compile time until the section and schema move together.
pub(crate) const FIELDS: [Setting; TABLE.len()] = {
    use crust_app::settings::store::{schema, values::NOWHERE};
    let mut fields = [NOWHERE; TABLE.len()];
    assert!(TABLE.len() == schema::TABLE.len());
    let mut i = 0;
    while i < TABLE.len() {
        let field = schema::TABLE[i].at;
        if field.is_empty() {
            assert!(TABLE[i].at == table::record::NOWHERE);
        } else {
            assert!(field.start() == TABLE[i].at as usize);
        }
        fields[i] = field;
        i += 1;
    }
    fields
};

const FAMILY_BYTES: u8 = 32;
const NAME_BYTES: u8 = 128;
/// Saved as this number since the built-in families had several names.
const STORED_FAMILY: u64 = 1;

// The physical front buttons and the role of each: Back, Confirm, Left, Right.
const FRONT_KEYS: [&CStr; 4] = [
    c"frontButtonBack",
    c"frontButtonConfirm",
    c"frontButtonLeft",
    c"frontButtonRight",
];
const FRONT_FIELDS: [At; 4] = [
    at::frontButtonBack,
    at::frontButtonConfirm,
    at::frontButtonLeft,
    at::frontButtonRight,
];

fn clamp(value: u8, limit: u8, default: u8) -> u8 {
    if value < limit {
        value
    } else {
        default
    }
}
unsafe fn put_text(json: &JsonOps, key: &'static CStr, kind: JsonWrite, text: Bytes) {
    (json.put)(json.ctx, &JsonPath::root(key), kind as u32, 0, text);
}

/// Write every setting of this board.
#[inline(never)]
pub(super) unsafe fn write(json: &JsonOps, span: wire::Span) {
    use crust_app::settings::store::values::at;
    let (r, radio) = published();
    let board = screen_board(false, live().get(at::slideSwitchAction));
    let number = |key, value: u8| json.root_put(key, JsonWrite::Number, value.into());
    for (row, field) in TABLE.iter().zip(FIELDS.iter()) {
        if !row.stored(board) {
            continue;
        }
        match row.kind {
            Kind::Family => json.root_put(row.key, JsonWrite::Number, STORED_FAMILY),
            Kind::Text(_) => {
                wire::name(json, row.key, &r, *field, span);
            }
            _ => number(row.key, r.get(*field)),
        }
    }
    const FRONT: [Setting; 4] = [
        at::frontButtonBack,
        at::frontButtonConfirm,
        at::frontButtonLeft,
        at::frontButtonRight,
    ];
    for (&key, &field) in FRONT_KEYS.iter().zip(&FRONT) {
        number(key, r.get(field));
    }
    number(c"fontSize", r.get(at::fontPointSize));
    for &(key, field) in &[
        (c"sdFontFamilyName", at::sdFontFamilyName),
        (c"uiFontFamilyName", at::uiFontFamilyName),
        (c"dictionaryName", at::dictionaryName),
    ] {
        if !r.is_empty(field) {
            wire::name(json, key, &r, field, span);
        }
    }
    number(c"longPressMenuFunction", r.get(at::longPressMenuFunction));
    number(c"shortPwrBtn", r.get(at::shortPwrBtn));
    number(c"doublePwrBtn", r.get(at::doublePwrBtn));
    let code = i18n::language_code(r.get(at::language));
    let code = Bytes {
        data: code.as_ptr(),
        len: code.len(),
    };
    put_text(json, c"language", JsonWrite::String, code);
    let layouts = r.layouts();
    if layouts != 0 {
        json.root_put(c"keyboardLayouts", JsonWrite::Number, layouts.into());
    }
    ble::xp_store_ble_write(&*radio, json);
}

/// Rows that every file has carried unchanged. A bad number keeps the live
/// value, a range takes the nearest limit.
unsafe fn read_rows(json: &JsonOps, r: Record, board: Board) {
    for row in TABLE.iter().filter(|row| row.stored(board)) {
        if let Kind::Text(capacity) = row.kind {
            if json.root_num(row.key, JsonQuery::IsString, 0) != 0 {
                read_text(json, r, row.key, row.at, capacity);
            }
            continue;
        }
        let live = r.get(row.at);
        let value = json.root_num(row.key, JsonQuery::U8, live.into()) as u8;
        let value = match row.kind {
            Kind::Range(min, max, _) => value.clamp(min, max),
            Kind::Toggle => clamp(value, 2, live),
            _ => clamp(value, row.count(board), live),
        };
        r.set(row.at, value);
    }
}
unsafe fn read_text(json: &JsonOps, r: Record, key: &'static CStr, at: At, capacity: u8) {
    copy_field(r.field(at), capacity.into(), json.root_text(key));
}

/// Read settings.json. True when an old form was read, so that the file must be
/// written again.
/// # Safety
/// `json` is a parsed document, valid for the call.
#[no_mangle]
pub unsafe extern "C" fn xp_settings_read(json: *const JsonOps) -> bool {
    let json = &*json;
    let (r, board) = (record(), board(false));
    read_rows(json, r, board);
    let missing = |key| json.root_num(key, JsonQuery::Null, 0) != 0;
    let byte = |key, default: u8| json.root_num(key, JsonQuery::U8, default.into()) as u8;
    let mut resave = false;

    if missing(c"pluginsEnabled") {
        r.set(at::pluginsEnabled, scan::installed().into());
        resave = true;
    }
    let has_width = json.root_num(c"paragraphIndentSpaces", JsonQuery::IsInt, 0) != 0;
    let width = json.root_num(c"paragraphIndentSpaces", JsonQuery::Int, 0) as i32;
    let indent = if has_width {
        width.clamp(0, 5) as u8
    } else if r.get(at::extraParagraphSpacing) != 0 {
        0
    } else {
        2
    };
    r.set(at::paragraphIndentSpaces, indent);
    resave |= !has_width || !(0..=5).contains(&width);

    if missing(c"pageTurnGesture")
        && missing(c"previousPageGesture")
        && json.root_num(c"touchReaderControls", JsonQuery::IsU8, 0) != 0
    {
        // One setting used to hold the switch and the gesture: 1 to 3 are the
        // tap, swipe and inverted tap of today.
        let mode = byte(c"touchReaderControls", 0);
        if (1..=3).contains(&mode) {
            r.set(at::touchReaderControls, 1);
            r.set(at::pageTurnGesture, mode);
            r.set(at::previousPageGesture, mode);
            resave = true;
        }
    }
    if missing(c"sleepTimeoutMinutes") && !missing(c"sleepTimeout") {
        let legacy = clamp(byte(c"sleepTimeout", 2), 5, 2);
        r.set(
            at::sleepTimeoutMinutes,
            [1, 5, 10, 15, 30][usize::from(legacy)],
        );
        resave = true;
    }
    read_front(r, board, byte);
    if missing(c"sideButtonFollowOrientation") {
        r.set(at::sideButtonFollowOrientation, 0);
        resave = true;
    }

    const LIGHT: u8 = POWER_ACTIONS - 1;
    let default = if board.has(fact::DOUBLE_IS_LIGHT) {
        LIGHT
    } else {
        0
    };
    let legacy = if missing(c"doubleClickPwrLight") {
        default
    } else if byte(c"doubleClickPwrLight", 1) != 0 {
        LIGHT
    } else {
        0
    };
    let double = clamp(byte(c"doublePwrBtn", legacy), POWER_ACTIONS, default);
    r.set(at::doublePwrBtn, double);

    read_text(
        json,
        r,
        c"uiFontFamilyName",
        at::uiFontFamilyName,
        NAME_BYTES,
    );
    let size = byte(c"fontSize", 14);
    // Four sizes with names, before the setting held points.
    let points = if size <= 3 { 12 + size * 2 } else { size };
    r.set(at::fontPointSize, points);
    resave |= size <= 3;
    let family = byte(c"fontFamily", STORED_FAMILY as u8);
    r.set(at::fontFamily, 0);
    let long_press = clamp(byte(c"longPressMenuFunction", 1), LONG_PRESS_ACTIONS, 1);
    r.set(at::longPressMenuFunction, long_press);
    r.set(
        at::shortPwrBtn,
        clamp(byte(c"shortPwrBtn", 0), POWER_ACTIONS, 0),
    );
    if board.has(fact::HOME_KEY)
        && missing(c"homeButtonLongPressAction")
        && !missing(c"longPressMenuFunction")
    {
        if let Some(&action) = [6, 1, 7, 8, 9, 11].get(usize::from(long_press)) {
            r.set(at::homeButtonLongPressAction, action);
            resave = true;
        }
    }
    read_text(
        json,
        r,
        c"sdFontFamilyName",
        at::sdFontFamilyName,
        FAMILY_BYTES,
    );
    if r.get(at::sdFontFamilyName) == 0 {
        // These two families moved from the firmware to the card.
        let moved: &[u8] = match family {
            0 => b"NotoSerif",
            2 => b"OpenDyslexic",
            _ => b"",
        };
        r.put_text(at::sdFontFamilyName, FAMILY_BYTES, moved);
    }
    resave |= family != STORED_FAMILY as u8;
    read_text(json, r, c"dictionaryName", at::dictionaryName, NAME_BYTES);
    if json.root_num(c"language", JsonQuery::IsString, 0) != 0 {
        let code = json.root_text(c"language").data.cast();
        r.set(at::language, crate::i18n::xp_i18n_language_from_code(code));
    }
    if json.root_num(c"keyboardLayouts", JsonQuery::IsU16, 0) != 0 {
        let layouts = json.root_num(c"keyboardLayouts", JsonQuery::U16, 0) as u16;
        r.field(at::keyboardLayouts)
            .cast::<u16>()
            .write_unaligned(layouts);
    }

    // Tight, Normal, Wide and Extra Wide (0 to 3) became 1.1 to 1.45.
    if missing(c"lineHeight") && json.root_num(c"lineSpacing", JsonQuery::IsU8, 0) != 0 {
        let legacy = byte(c"lineSpacing", 0);
        r.set(at::lineSpacing, if legacy < 6 { legacy + 1 } else { 2 });
        resave = true;
    }
    resave |= !ble::xp_store_ble_read(&mut *r.field(at::ble).cast::<Config>(), json);
    resave
}

/// Which physical button does what. Two buttons with one role reset all four.
fn read_front(r: Record, board: Board, byte: impl Fn(&'static CStr, u8) -> u8) {
    let mut roles = [0, 1, 2, 3];
    if board.has(fact::FRONT_KEYS) {
        for (i, key) in FRONT_KEYS.into_iter().enumerate() {
            roles[i] = clamp(byte(key, i as u8), 4, i as u8);
        }
        if roles.iter().fold(0, |seen, role| seen | 1 << role) != 0b1111 {
            roles = [0, 1, 2, 3];
        }
    }
    for (field, role) in FRONT_FIELDS.into_iter().zip(roles) {
        r.set(field, role);
    }
}

/// Write settings.json for the native callers.
/// # Safety
/// `json` is an open wire output. `span` grows its sink by the requested
/// length, returning a writable tail until the next append or null on failure.
#[no_mangle]
pub unsafe extern "C" fn xp_settings_write(json: *const JsonOps, span: wire::Span) {
    write(&*json, span);
}
