//! Exercise the application library without enabling its test configuration.
#![forbid(unsafe_code)]
use crust_app::settings::{
    store::values::Image,
    store::{
        codec::{self, Query},
        schema::{fact, Board},
        values::{at, Document as _, Get, Read, Write, BYTES, FIELDS},
        Key,
    },
};
use xp_core::i18n;

#[derive(Debug, PartialEq, Eq)]
enum Value {
    Number(i64),
    String(Vec<u8>),
    Name(Vec<u8>),
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Document(Vec<(&'static str, Value)>);

impl Document {
    fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|row| row.0 == key).map(|row| &row.1)
    }
    fn set(&mut self, key: &'static str, value: Value) {
        self.0.retain(|row| row.0 != key);
        self.0.push((key, value));
    }
}

impl Document {
    fn number(&self, key: Key, query: Query, default: u64) -> u64 {
        let value = self.get(key.name());
        let number = match value {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        };
        let unsigned = number.and_then(|n| u64::try_from(n).ok());
        let fits = |limit| unsigned.filter(|&v| v <= limit);
        match query {
            Query::Null => value.is_none().into(),
            Query::IsInt => number.is_some_and(|v| i32::try_from(v).is_ok()).into(),
            Query::Int => number.unwrap_or_default() as u64,
            Query::IsU8 => fits(255).is_some().into(),
            Query::U8 => fits(255).unwrap_or(default),
            Query::IsU16 => fits(65535).is_some().into(),
            Query::U16 => fits(65535).unwrap_or(default),
            Query::IsString => matches!(value, Some(Value::String(_) | Value::Name(_))).into(),
        }
    }
    fn text(&self, key: Key) -> &[u8] {
        match self.get(key.name()) {
            Some(Value::String(v) | Value::Name(v)) => v,
            _ => &[],
        }
    }
    fn read(&self, data: &mut Image, board: Board) -> bool {
        codec::read(
            data,
            board,
            |k, q, d| self.number(k, q, d),
            |r, f, k| r.put_text(f, self.text(k)),
            |k| i18n::language_from_code(crust_app::settings::store::values::text(self.text(k))),
            || true,
        )
    }
}

fn board(touch: bool) -> Board {
    // Save.cpp and StoreTestBoard.h use this set for the persistence vectors.
    use fact::*;
    let mut bits = 0;
    for i in [
        FADING_FIX,
        LIGHT_BUILD,
        WARM_BUILD,
        HAPTIC_BUILD,
        SLIDE_BUILD,
        LIGHT,
        DOUBLE_CLICK,
        COVER_GRID,
        FRONT_KEYS,
    ] {
        bits |= 1 << i;
    }
    if touch {
        bits |= 1 << TOUCH | 1 << HOME_KEY;
    }
    Board::new(bits, 0, false)
}

fn defaults() -> Image {
    let mut data = Image::empty();
    data.initialize(false);
    data
}

fn save(settings: &Image, board: Board) -> Document {
    let document = std::cell::RefCell::new(Document::default());
    let emit = |key: Key, v| document.borrow_mut().0.push((key.name(), v));
    codec::write(
        settings,
        board,
        |key, n| emit(key, Value::Number(n.into())),
        |key, field, optional| {
            let bytes = settings.text(field).into();
            emit(
                key,
                if optional {
                    Value::Name(bytes)
                } else {
                    Value::String(bytes)
                },
            );
        },
        |key, id| emit(key, Value::String(i18n::language_code(id).into())),
    );
    document.into_inner()
}

#[test]
fn every_field_stays_inside_its_own_range() {
    assert_eq!((size_of::<Image>(), align_of::<Image>()), (704, 1));
    let header = include_str!("../../../crates/xp-ffi/include/xp_settings_table.h");
    let mut count = 0;
    for &(name, key) in FIELDS {
        let expected = format!("X({name}, {}, {})", key.start(), key.len());
        assert!(header.contains(&expected), "{expected}");
        let mut data = Image::empty();
        data.field_mut(key).fill(0xa5);
        let mut bytes = [0; BYTES];
        bytes[key.start()..key.start() + key.len()].fill(0xa5);
        assert_eq!(data.bytes(), &bytes);
        count += 1;
    }
    assert_eq!(count, 86);
    let mut data = defaults();
    data.set_layouts(0xa517);
    assert_eq!(data.layouts(), 0xa517);
    assert_eq!(&data.bytes()[430..437], &[0, 0x17, 0xa5, 0, 0, 0, 1]);
    data.initialize(true);
    assert_eq!(data.get(at::doublePwrBtn), 10);
    data.initialize(false);
    assert_eq!(data.bytes(), defaults().bytes());
}

#[test]
fn default_document_keeps_the_key_order_and_values_before_the_radio_fields() {
    let parent = include_str!("../../../../test/settings_store/settings-parent.json");
    let mut raw = String::from("{");
    for (key, value) in save(&defaults(), board(false)).0 {
        raw.push_str(&format!("\\\"{key}\\\":"));
        match value {
            Value::Number(n) => raw.push_str(&n.to_string()),
            Value::String(bytes) => {
                raw.push_str(&format!("\\\"{}\\\"", std::str::from_utf8(&bytes).unwrap()))
            }
            Value::Name(_) => panic!("unexpected optional name"),
        }
        raw.push(',');
    }
    raw.push_str("\\\"blePageTurnerEnabled\\\":");
    assert!(
        parent.split_once("\"changed\"").unwrap().0.contains(&raw),
        "{raw}"
    );
}

#[test]
fn native_round_trip_does_not_request_another_save() {
    for touch in [false, true] {
        let mut data = defaults();
        data.put_text(at::dictionaryName, &[b'd'; 127]);
        data.put_text(at::sdFontFamilyName, b"Example");
        data.put_text(at::uiFontFamilyName, b"Menu");
        data.set_layouts(0x8020);
        data.set(at::language, i18n::language_from_code(b"FR"));
        let first = save(&data, board(touch));
        let mut next = defaults();
        assert!(!first.read(&mut next, board(touch)));
        assert_eq!(save(&next, board(touch)), first);
    }
}

#[test]
fn migration_and_invalid_fields_preserve_the_previous_rules() {
    use Value::*;
    let mut doc = Document::default();
    for (key, val) in [
        ("fontFamily", 2),
        ("fontSize", 3),
        ("paragraphIndentSpaces", -1),
        ("sleepTimeout", 3),
        ("lineSpacing", 4),
        ("touchReaderControls", 3),
        ("frontButtonBack", 1),
        ("frontButtonRight", 1),
        ("keyboardLayouts", 65536),
        ("doubleClickPwrLight", 1),
        ("shortPwrBtn", 255),
        ("longPressMenuFunction", 4),
        ("wordSpacing", 201),
        ("screenInverted", 2),
    ] {
        doc.set(key, Number(val));
    }
    doc.set("dictionaryName", String(b"abc\0def".to_vec()));
    doc.set("uiFontFamilyName", String(vec![b'U'; 200]));
    let mut data = defaults();
    data.set_layouts(9);
    assert!(doc.read(&mut data, board(true)));
    for (field, value) in [
        (at::fontPointSize, 18),
        (at::paragraphIndentSpaces, 0),
        (at::sleepTimeoutMinutes, 15),
        (at::lineSpacing, 5),
        (at::touchReaderControls, 1),
        (at::pageTurnGesture, 3),
        (at::previousPageGesture, 3),
        (at::frontButtonBack, 0),
        (at::frontButtonRight, 3),
        (at::doublePwrBtn, 10),
        (at::shortPwrBtn, 0),
        (at::homeButtonLongPressAction, 9),
        (at::pluginsEnabled, 1),
        (at::wordSpacing, 200),
        (at::screenInverted, 0),
    ] {
        assert_eq!(data.get(field), value, "{field:?}");
    }
    assert_eq!(data.layouts(), 9);
    assert_eq!(data.text(at::sdFontFamilyName), b"OpenDyslexic");
    assert_eq!(data.text(at::dictionaryName), b"abc");
    assert_eq!(data.text(at::uiFontFamilyName), &[b'U'; 127]);
}
