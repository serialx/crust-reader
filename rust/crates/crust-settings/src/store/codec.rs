#![forbid(unsafe_code)]
//! On-disk order, board selection and migration. The platform supplies a
//! parsed document and appends the radio owner's fields after this pass.
use super::schema::{fact, Board, Kind, LONG_PRESS_ACTIONS, POWER_ACTIONS, TABLE};
use super::values::{at, Document, Field, Write};

use super::Key;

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

pub enum Value {
    Number(u16),
    Field(Field),
    Name(Field),
    Language(u8),
}

/// Saved as this number since the built-in families had several names.
const STORED_FAMILY: u16 = 1;

// The physical front buttons and the role of each: Back, Confirm, Left, Right.
const FRONT_KEYS: [Key; 4] = [
    key!("frontButtonBack"),
    key!("frontButtonConfirm"),
    key!("frontButtonLeft"),
    key!("frontButtonRight"),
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
#[inline(always)]
pub fn write(r: &impl Document, board: Board, mut emit: impl FnMut(Key, Value)) {
    for row in TABLE.iter().filter(|row| row.stored(board)) {
        match row.kind {
            Kind::Family => emit(row.key, Value::Number(STORED_FAMILY)),
            Kind::Text(_) => emit(row.key, Value::Field(row.at)),
            _ => emit(row.key, Value::Number(r.get(row.at).into())),
        }
    }
    for (key, field) in FRONT_KEYS.into_iter().zip(FRONT_FIELDS) {
        emit(key, Value::Number(r.get(field).into()));
    }
    emit(
        key!("fontSize"),
        Value::Number(r.get(at::fontPointSize).into()),
    );
    for (key, field) in [
        (key!("sdFontFamilyName"), at::sdFontFamilyName),
        (key!("uiFontFamilyName"), at::uiFontFamilyName),
        (key!("dictionaryName"), at::dictionaryName),
    ] {
        if !r.is_empty(field) {
            emit(key, Value::Name(field));
        }
    }
    emit(
        key!("longPressMenuFunction"),
        Value::Number(r.get(at::longPressMenuFunction).into()),
    );
    emit(
        key!("shortPwrBtn"),
        Value::Number(r.get(at::shortPwrBtn).into()),
    );
    emit(
        key!("doublePwrBtn"),
        Value::Number(r.get(at::doublePwrBtn).into()),
    );
    emit(key!("language"), Value::Language(r.get(at::language)));
    let layouts = r.layouts();
    if layouts != 0 {
        emit(key!("keyboardLayouts"), Value::Number(layouts));
    }
}

/// Rows that every file has carried unchanged. A bad number keeps the live
/// value, a range takes the nearest limit.
fn read_rows<R: Write>(
    number: &impl Fn(Key, Query, u64) -> u64,
    text: &mut impl FnMut(&mut R, Field, Key),
    r: &mut R,
    board: Board,
) {
    for row in TABLE.iter().filter(|row| row.stored(board)) {
        if let Kind::Text(_) = row.kind {
            if number(row.key, Query::IsString, 0) != 0 {
                text(r, row.at, row.key);
            }
            continue;
        }
        let live = r.get(row.at);
        let value = number(row.key, Query::U8, live.into()) as u8;
        let value = match row.kind {
            Kind::Range(min, max, _) => value.clamp(min, max),
            Kind::Toggle => clamp(value, 2, live),
            _ => clamp(value, row.count(board), live),
        };
        r.set(row.at, value);
    }
}
/// Return whether a migration requires the loaded file to be saved again.
/// Text is copied within the lookup. The next lookup can reuse its buffer.
pub fn read<R: Document>(
    r: &mut R,
    board: Board,
    number: impl Fn(Key, Query, u64) -> u64,
    mut text: impl FnMut(&mut R, Field, Key),
    language: impl FnOnce(Key) -> u8,
    plugins_installed: impl FnOnce() -> bool,
) -> bool {
    read_rows(&number, &mut text, r, board);
    let byte = |key, default: u8| number(key, Query::U8, default.into()) as u8;
    let missing = |key| number(key, Query::Null, 0) != 0;
    let mut resave = false;

    if missing(key!("pluginsEnabled")) {
        r.set(at::pluginsEnabled, plugins_installed().into());
        resave = true;
    }
    let has_width = number(key!("paragraphIndentSpaces"), Query::IsInt, 0) != 0;
    let width = number(key!("paragraphIndentSpaces"), Query::Int, 0) as i32;
    let indent = if has_width {
        width.clamp(0, 5) as u8
    } else if r.get(at::extraParagraphSpacing) != 0 {
        0
    } else {
        2
    };
    r.set(at::paragraphIndentSpaces, indent);
    resave |= !has_width || !(0..=5).contains(&width);

    if missing(key!("pageTurnGesture"))
        && missing(key!("previousPageGesture"))
        && number(key!("touchReaderControls"), Query::IsU8, 0) != 0
    {
        // One setting used to hold the switch and the gesture: 1 to 3 are the
        // tap, swipe and inverted tap of today.
        let mode = byte(key!("touchReaderControls"), 0);
        if (1..=3).contains(&mode) {
            r.set(at::touchReaderControls, 1);
            r.set(at::pageTurnGesture, mode);
            r.set(at::previousPageGesture, mode);
            resave = true;
        }
    }
    if missing(key!("sleepTimeoutMinutes")) && !missing(key!("sleepTimeout")) {
        let legacy = clamp(byte(key!("sleepTimeout"), 2), 5, 2);
        r.set(
            at::sleepTimeoutMinutes,
            [1, 5, 10, 15, 30][usize::from(legacy)],
        );
        resave = true;
    }
    read_front(r, board, byte);
    if missing(key!("sideButtonFollowOrientation")) {
        r.set(at::sideButtonFollowOrientation, 0);
        resave = true;
    }

    const LIGHT: u8 = POWER_ACTIONS - 1;
    let default = if board.has(fact::DOUBLE_IS_LIGHT) {
        LIGHT
    } else {
        0
    };
    let legacy = if missing(key!("doubleClickPwrLight")) {
        default
    } else if byte(key!("doubleClickPwrLight"), 1) != 0 {
        LIGHT
    } else {
        0
    };
    let double = clamp(byte(key!("doublePwrBtn"), legacy), POWER_ACTIONS, default);
    r.set(at::doublePwrBtn, double);

    text(r, at::uiFontFamilyName, key!("uiFontFamilyName"));
    let size = byte(key!("fontSize"), 14);
    // Four sizes with names, before the setting held points.
    let points = if size <= 3 { 12 + size * 2 } else { size };
    r.set(at::fontPointSize, points);
    resave |= size <= 3;
    let family = byte(key!("fontFamily"), STORED_FAMILY as u8);
    r.set(at::fontFamily, 0);
    let long_press = clamp(
        byte(key!("longPressMenuFunction"), 1),
        LONG_PRESS_ACTIONS,
        1,
    );
    r.set(at::longPressMenuFunction, long_press);
    r.set(
        at::shortPwrBtn,
        clamp(byte(key!("shortPwrBtn"), 0), POWER_ACTIONS, 0),
    );
    if board.has(fact::HOME_KEY)
        && missing(key!("homeButtonLongPressAction"))
        && !missing(key!("longPressMenuFunction"))
    {
        if let Some(&action) = [6, 1, 7, 8, 9, 11].get(usize::from(long_press)) {
            r.set(at::homeButtonLongPressAction, action);
            resave = true;
        }
    }
    text(r, at::sdFontFamilyName, key!("sdFontFamilyName"));
    if r.is_empty(at::sdFontFamilyName) {
        // These two families moved from the firmware to the card.
        let moved: &[u8] = match family {
            0 => b"NotoSerif",
            2 => b"OpenDyslexic",
            _ => b"",
        };
        r.put_text(at::sdFontFamilyName, moved);
    }
    resave |= family != STORED_FAMILY as u8;
    text(r, at::dictionaryName, key!("dictionaryName"));
    if number(key!("language"), Query::IsString, 0) != 0 {
        r.set(at::language, language(key!("language")));
    }
    if number(key!("keyboardLayouts"), Query::IsU16, 0) != 0 {
        let layouts = number(key!("keyboardLayouts"), Query::U16, 0) as u16;
        r.set_layouts(layouts);
    }

    // Tight, Normal, Wide and Extra Wide (0 to 3) became 1.1 to 1.45.
    if missing(key!("lineHeight")) && number(key!("lineSpacing"), Query::IsU8, 0) != 0 {
        let legacy = byte(key!("lineSpacing"), 0);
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
