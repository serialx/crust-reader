//! Step 60 TextRows.cpp contracts at the shipping Text visit and file boundary.
#![forbid(unsafe_code)]
use crust_app::settings::store::values::at;
use xp_ffi_tests::{begin, events, fail_write, family, file, get, reload, Screen};

const MKDIR: &str = "mkdir:/.crosspoint";
const WRITE: &str = "writeFile:/.crosspoint/settings.json";
const FONT: [&str; 5] = ["load", "unlock", MKDIR, WRITE, "update"];

fn start() -> String {
    // Step 60 native Save.cpp, defaults[-2]. This document contains only
    // simple ASCII strings. Preserve every byte, including the order of keys.
    let bytes = include_str!("../../../../test/settings_store/settings-parent.json")
        .lines()
        .find(|s| s.contains(r#"{\"sleepScreen\":"#))
        .unwrap()
        .trim()
        .strip_prefix('"')
        .unwrap()
        .strip_suffix("\",")
        .unwrap()
        .replace("\\\"", "\"");
    begin(&bytes);
    bytes
}
fn number(bytes: &str, key: &str, old: u8, new: u8) -> String {
    let original = format!("\"{key}\":{old},");
    assert!(bytes.contains(&original));
    bytes.replace(&original, &format!("\"{key}\":{new},"))
}
fn activate(tab: u8, row: i32) -> Screen {
    let visit = Screen::open(tab);
    visit.select(row);
    visit.confirm();
    visit
}

#[test]
fn popup_choices_save_native_bytes_without_another_update() {
    let mut bytes = start();
    let mut choices = 0;
    for (tab, row, slot, key, first, step, count) in [
        (2, 0, at::lineSpacing, "lineHeight", 0, 1, 7),
        (2, 1, at::wordSpacing, "wordSpacing", 50, 25, 7),
        (2, 2, at::characterSpacing, "characterSpacing", 0, 1, 5),
        (
            2,
            4,
            at::paragraphIndentSpaces,
            "paragraphIndentSpaces",
            0,
            1,
            6,
        ),
        (2, 5, at::paragraphAlignment, "paragraphAlignment", 0, 1, 5),
        (2, 6, at::screenMargin, "screenMargin", 5, 5, 8),
        #[cfg(feature = "vector-fonts")]
        (3, 4, at::publisherFonts, "publisherFonts", 0, 1, 3),
    ] {
        for i in 0..=count {
            let old = get(slot);
            let screen = activate(tab, row);
            assert_eq!(events(), ["update"]);
            assert_eq!(get(slot), old);
            assert_eq!(file(), bytes);
            if i == count {
                screen.choose(count, None);
                assert_eq!(get(slot), old);
                assert!(events().is_empty());
            } else {
                screen.choose(count, Some(i));
                choices += 1;
                assert_eq!(events(), [MKDIR, WRITE]);
                let new = first + step * i as u8;
                assert_eq!(get(slot), new);
                // The Save.cpp board omits the vector-only key even when
                // the visit offers it, as did TextRows.cpp's store fixture.
                if slot != at::publisherFonts {
                    bytes = number(&bytes, key, old, new);
                }
            }
            assert_eq!(file(), bytes);
        }
    }
    // settings_family selects the vector board. The workspace also checks SD load.
    assert_eq!(choices, if cfg!(feature = "app-test") { 38 } else { 41 });
}

#[test]
fn toggles_write_before_requesting_update() {
    let mut bytes = start();
    for (tab, row, slot, key) in [
        (2, 3, at::extraParagraphSpacing, "extraParagraphSpacing"),
        (3, 0, at::focusReadingEnabled, "focusReadingEnabled"),
        (3, 1, at::hyphenationEnabled, "hyphenationEnabled"),
        (3, 2, at::embeddedStyle, "embeddedStyle"),
        (3, 3, at::textAntiAliasing, "textAntiAliasing"),
    ] {
        for _ in 0..2 {
            let old = get(slot);
            let _visit = activate(tab, row);
            assert_eq!(events(), [MKDIR, WRITE, "update"]);
            assert_eq!(get(slot), 1 - old);
            bytes = number(&bytes, key, old, 1 - old);
            assert_eq!(file(), bytes);
        }
    }
}

#[test]
fn rejected_paint_during_font_wait_then_retry_and_reopen() {
    let defaults = start();
    // Native changed[-2] places the optional SD name immediately after fontSize.
    let sample = defaults.replace(
        r#""fontSize":14,"#,
        r#""fontSize":14,"sdFontFamilyName":"Sample","#,
    );
    let large = number(&sample, "fontSize", 14, 18);
    for (tab, before, after) in [(0, &defaults, &sample), (1, &sample, &large)] {
        let screen = Screen::open(tab);
        screen.select(1);
        screen.reject_during_wait();
        assert_eq!(events(), ["update", "unlock"]);
        assert_eq!(file(), *before);
        assert_eq!(family().is_empty(), tab == 0);
        assert_eq!(get(at::fontPointSize), 14);
        screen.repaint();
        screen.confirm();
        assert_eq!(events(), FONT);
        assert_eq!(family(), b"Sample");
        assert_eq!(get(at::fontPointSize), if tab == 0 { 14 } else { 18 });
        assert_eq!(file(), *after);
        screen.confirm();
        assert!(events().is_empty(), "the selected row is now current");
    }
    {
        let visit = activate(0, 1);
        assert!(events().is_empty());
        assert_eq!(file(), large);
        visit.previous();
        visit.confirm();
        assert_eq!(events(), FONT);
        assert!(family().is_empty());
        assert_eq!(get(at::fontPointSize), 18);
        assert_eq!(file(), number(&defaults, "fontSize", 14, 18));
    }
    let _visit = activate(1, 1);
    assert!(events().is_empty());
}

#[test]
fn failed_write_keeps_the_live_edit_until_reload() {
    let old_file = start();
    let old = get(at::extraParagraphSpacing);
    fail_write();
    drop(activate(2, 3));
    assert_eq!(events(), [MKDIR, WRITE, "update"]);
    assert_eq!(file(), old_file);
    assert_eq!(get(at::extraParagraphSpacing), 1 - old);
    reload();
    assert_eq!(get(at::extraParagraphSpacing), old);
    assert_eq!(file(), old_file);
}

// These connections are outside the Rust visit and file modules. A change in
// the shell or in the native callbacks must trigger review of the test platform.
#[test]
fn native_save_binding() {
    let shell = include_str!("../../../crates/xp-ffi/src/app/settings.rs");
    assert!(shell.contains("fn save_edit() {\n    crate::settings::save::save();\n}"));
    let settings = include_str!("../../../../src/CrossPointSettings.cpp");
    assert!(settings
        .contains("SETTINGS.beginReaderSave(CrossPointSettings::getFilePath(), slot, sink, file)"));
    let path = include_str!("../../../../src/CrossPointSettings.h");
    assert!(path.contains(r#"getFilePath() { return "/.crosspoint/settings.json"; }"#));
    let ops = include_str!("../../../crates/xp-ffi/include/xp_settings.h");
    assert!(ops.contains("XP_PERSISTLEAF_MKDIR = 3,"));
    assert!(ops.contains("XP_PERSISTLEAF_WRITE = 5,"));
    let store = include_str!("../../../../lib/Serialization/PersistableStore.cpp");
    assert!(store.contains(r#"if (op == XP_PERSISTLEAF_MKDIR) Storage.mkdir("/.crosspoint")"#));
    assert!(store.contains(
        "if (op == XP_PERSISTLEAF_WRITE) return Storage.writeFile(owner.path, owner.bytes)"
    ));
}
