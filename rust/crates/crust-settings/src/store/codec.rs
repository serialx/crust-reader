#![forbid(unsafe_code)]
//! On-disk order, board selection and migration. The platform supplies a
//! parsed document and appends the radio owner's fields after this pass.
use super::schema::{fact, Board, Kind, LONG_PRESS_ACTIONS, POWER_ACTIONS, TABLE};
use super::values::{at, Field, Read, Write};

pub type Key = &'static str;

/// A failed conversion keeps the supplied fallback. Type tests are separate
/// because migrating old documents depends on both value and representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    Null,
    IsInt,
    Int,
    IsU8,
    U8,
    IsU16,
    U16,
    IsString,
}

pub trait Input {
    fn number(&self, key: Key, query: Query, default: u64) -> u64;
    fn text(&self, key: Key) -> &[u8];
    fn language(&self, code: &[u8]) -> u8;
    fn plugins_installed(&self) -> bool;
}

pub trait Output {
    fn number(&mut self, key: Key, value: u64);
    fn text(&mut self, key: Key, text: &[u8]);
    fn name(&mut self, key: Key, text: &[u8]);
    fn language(&mut self, value: u8);
}

/// Saved as this number since the built-in families had several names.
const STORED_FAMILY: u64 = 1;

// The physical front buttons and the role of each: Back, Confirm, Left, Right.
const FRONT_KEYS: [Key; 4] = [
    "frontButtonBack",
    "frontButtonConfirm",
    "frontButtonLeft",
    "frontButtonRight",
];
const FRONT_FIELDS: [Field; 4] = [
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
/// The caller finishes the radio fields, flush and any backup before
/// releasing the document, including after an append failure.
#[inline(never)]
pub fn write(r: &impl Read, board: Board, json: &mut impl Output) {
    for row in TABLE.iter().filter(|row| row.stored(board)) {
        match row.kind {
            Kind::Family => json.number(row.key, STORED_FAMILY),
            Kind::Text(_) => json.text(row.key, r.text(row.at)),
            _ => json.number(row.key, r.get(row.at).into()),
        }
    }
    for (key, field) in FRONT_KEYS.into_iter().zip(FRONT_FIELDS) {
        json.number(key, r.get(field).into());
    }
    json.number("fontSize", r.get(at::fontPointSize).into());
    for (key, field) in [
        ("sdFontFamilyName", at::sdFontFamilyName),
        ("uiFontFamilyName", at::uiFontFamilyName),
        ("dictionaryName", at::dictionaryName),
    ] {
        if r.get(field) != 0 {
            json.name(key, r.text(field));
        }
    }
    json.number(
        "longPressMenuFunction",
        r.get(at::longPressMenuFunction).into(),
    );
    json.number("shortPwrBtn", r.get(at::shortPwrBtn).into());
    json.number("doublePwrBtn", r.get(at::doublePwrBtn).into());
    json.language(r.get(at::language));
    let layouts = r.layouts();
    if layouts != 0 {
        json.number("keyboardLayouts", layouts.into());
    }
}

/// Rows that every file has carried unchanged. A bad number keeps the live
/// value, a range takes the nearest limit.
fn read_rows(json: &impl Input, r: &mut impl Write, board: Board) {
    for row in TABLE.iter().filter(|row| row.stored(board)) {
        if let Kind::Text(_) = row.kind {
            if json.number(row.key, Query::IsString, 0) != 0 {
                r.put_text(row.at, json.text(row.key));
            }
            continue;
        }
        let live = r.get(row.at);
        let value = json.number(row.key, Query::U8, live.into()) as u8;
        let value = match row.kind {
            Kind::Range(min, max, _) => value.clamp(min, max),
            Kind::Toggle => clamp(value, 2, live),
            _ => clamp(value, row.count(board), live),
        };
        r.set(row.at, value);
    }
}
/// Return whether a migration requires the loaded file to be saved again.
pub fn read(r: &mut impl Write, board: Board, json: &impl Input) -> bool {
    read_rows(json, r, board);
    let missing = |key| json.number(key, Query::Null, 0) != 0;
    let byte = |key, default: u8| json.number(key, Query::U8, default.into()) as u8;
    let mut resave = false;

    if missing("pluginsEnabled") {
        r.set(at::pluginsEnabled, json.plugins_installed().into());
        resave = true;
    }
    let has_width = json.number("paragraphIndentSpaces", Query::IsInt, 0) != 0;
    let width = json.number("paragraphIndentSpaces", Query::Int, 0) as i32;
    let indent = if has_width {
        width.clamp(0, 5) as u8
    } else if r.get(at::extraParagraphSpacing) != 0 {
        0
    } else {
        2
    };
    r.set(at::paragraphIndentSpaces, indent);
    resave |= !has_width || !(0..=5).contains(&width);

    if missing("pageTurnGesture")
        && missing("previousPageGesture")
        && json.number("touchReaderControls", Query::IsU8, 0) != 0
    {
        // One setting used to hold the switch and the gesture: 1 to 3 are the
        // tap, swipe and inverted tap of today.
        let mode = byte("touchReaderControls", 0);
        if (1..=3).contains(&mode) {
            r.set(at::touchReaderControls, 1);
            r.set(at::pageTurnGesture, mode);
            r.set(at::previousPageGesture, mode);
            resave = true;
        }
    }
    if missing("sleepTimeoutMinutes") && !missing("sleepTimeout") {
        let legacy = clamp(byte("sleepTimeout", 2), 5, 2);
        r.set(
            at::sleepTimeoutMinutes,
            [1, 5, 10, 15, 30][usize::from(legacy)],
        );
        resave = true;
    }
    read_front(r, board, byte);
    if missing("sideButtonFollowOrientation") {
        r.set(at::sideButtonFollowOrientation, 0);
        resave = true;
    }

    const LIGHT: u8 = POWER_ACTIONS - 1;
    let default = if board.has(fact::DOUBLE_IS_LIGHT) {
        LIGHT
    } else {
        0
    };
    let legacy = if missing("doubleClickPwrLight") {
        default
    } else if byte("doubleClickPwrLight", 1) != 0 {
        LIGHT
    } else {
        0
    };
    let double = clamp(byte("doublePwrBtn", legacy), POWER_ACTIONS, default);
    r.set(at::doublePwrBtn, double);

    r.put_text(at::uiFontFamilyName, json.text("uiFontFamilyName"));
    let size = byte("fontSize", 14);
    // Four sizes with names, before the setting held points.
    let points = if size <= 3 { 12 + size * 2 } else { size };
    r.set(at::fontPointSize, points);
    resave |= size <= 3;
    let family = byte("fontFamily", STORED_FAMILY as u8);
    r.set(at::fontFamily, 0);
    let long_press = clamp(byte("longPressMenuFunction", 1), LONG_PRESS_ACTIONS, 1);
    r.set(at::longPressMenuFunction, long_press);
    r.set(
        at::shortPwrBtn,
        clamp(byte("shortPwrBtn", 0), POWER_ACTIONS, 0),
    );
    if board.has(fact::HOME_KEY)
        && missing("homeButtonLongPressAction")
        && !missing("longPressMenuFunction")
    {
        if let Some(&action) = [6, 1, 7, 8, 9, 11].get(usize::from(long_press)) {
            r.set(at::homeButtonLongPressAction, action);
            resave = true;
        }
    }
    r.put_text(at::sdFontFamilyName, json.text("sdFontFamilyName"));
    if r.get(at::sdFontFamilyName) == 0 {
        // These two families moved from the firmware to the card.
        let moved: &[u8] = match family {
            0 => b"NotoSerif",
            2 => b"OpenDyslexic",
            _ => b"",
        };
        r.put_text(at::sdFontFamilyName, moved);
    }
    resave |= family != STORED_FAMILY as u8;
    r.put_text(at::dictionaryName, json.text("dictionaryName"));
    if json.number("language", Query::IsString, 0) != 0 {
        r.set(at::language, json.language(json.text("language")));
    }
    if json.number("keyboardLayouts", Query::IsU16, 0) != 0 {
        let layouts = json.number("keyboardLayouts", Query::U16, 0) as u16;
        r.set_layouts(layouts);
    }

    // Tight, Normal, Wide and Extra Wide (0 to 3) became 1.1 to 1.45.
    if missing("lineHeight") && json.number("lineSpacing", Query::IsU8, 0) != 0 {
        let legacy = byte("lineSpacing", 0);
        r.set(at::lineSpacing, if legacy < 6 { legacy + 1 } else { 2 });
        resave = true;
    }
    resave
}

/// Which physical button does what. Two buttons with one role reset all four.
fn read_front(r: &mut impl Write, board: Board, byte: impl Fn(Key, u8) -> u8) {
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
