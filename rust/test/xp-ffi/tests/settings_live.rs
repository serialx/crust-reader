#![forbid(unsafe_code)]
use crust_app::settings::{
    store::{
        live::PREFIX,
        values::{at, FIELDS},
    },
    Settings,
};
use std::sync::atomic::{AtomicU16, AtomicU8, Ordering::Relaxed};

#[test]
fn views_share_exact_widths() {
    fn shared<T: Send + Sync>() {}
    shared::<Settings>();
    let prefix = [const { AtomicU8::new(0) }; PREFIX];
    let layouts = AtomicU16::new(0);
    let resume = AtomicU8::new(0);
    let edit = Settings::new(&prefix, &layouts, &resume);
    let paint = edit;
    for &(_, field) in FIELDS {
        if field.len() == 1 {
            edit.set(field, 0x5a);
            assert_eq!(paint.get(field), 0x5a);
            let cell = if field == at::quickResumeSleepScreen {
                &resume
            } else {
                &prefix[field.start()]
            };
            assert_eq!(cell.swap(0, Relaxed), 0x5a);
        }
    }
    edit.set_layouts(0x80ff);
    assert_eq!(paint.layouts(), 0x80ff);
    assert_eq!(layouts.load(Relaxed), 0x80ff);
    assert!(prefix.iter().all(|b| b.load(Relaxed) == 0));
    assert_eq!(resume.load(Relaxed), 0);
}

#[test]
fn names_are_bounded_independent_copies() {
    let prefix = [const { AtomicU8::new(0xaa) }; PREFIX];
    let layouts = AtomicU16::new(0);
    let resume = AtomicU8::new(0);
    let store = Settings::new(&prefix, &layouts, &resume);
    for field in [
        at::uiFontFamilyName,
        at::dictionaryName,
        at::sdFontFamilyName,
        at::opdsDownloadFolder,
    ] {
        let mut copy = [0; 129];
        let n = field.len();
        store.replace_name(field, b"ab");
        assert!(store.matches(field, b"ab"));
        assert!(!store.matches(field, b"a"));
        assert_eq!(prefix[field.start() + 3].load(Relaxed), 0xaa);
        store.put_text(field, &[0xff; 128]);
        store.copy_name(field, &mut copy);
        store.put_text(field, b"q\0z");
        assert!(store.matches(field, b"q"));
        assert!(copy[..n - 1].iter().all(|b| *b == 0xff));
        assert_eq!(copy[n - 1], 0);
        assert!(prefix[field.start() + 1..field.start() + n]
            .iter()
            .all(|b| b.load(Relaxed) == 0));
        store.replace_name(field, &[]);
        assert!(store.is_empty(field));
    }
}

#[test]
fn text_commit_writes_the_selected_field_before_saving() {
    use crust_app::settings::text::Fields;
    use crust_app::settings_widgets::Text;
    let prefix = [const { AtomicU8::new(0) }; PREFIX];
    let layouts = AtomicU16::new(0);
    let resume = AtomicU8::new(0);
    let fields = Fields(Settings::new(&prefix, &layouts, &resume));
    for (tab, row, slot, first, step, count) in [
        (2, 0, at::lineSpacing, 0, 1, 7),
        (2, 1, at::wordSpacing, 50, 25, 7),
        (2, 2, at::characterSpacing, 0, 1, 5),
        (2, 4, at::paragraphIndentSpaces, 0, 1, 6),
        (2, 5, at::paragraphAlignment, 0, 1, 5),
        (2, 6, at::screenMargin, 5, 5, 8),
        (3, 4, at::publisherFonts, 0, 1, 3),
    ] {
        let mut state = Text::new(tab, 0, 0, 1, 1, 0);
        state.publisher_enabled = 1;
        for selection in 0..count {
            let old = fields.0.get(slot);
            let edit = state.edit(row, fields.sample());
            assert_eq!(fields.0.get(slot), old);
            let mut saves = 0;
            fields.commit(edit, selection, || {
                saves += 1;
                assert_eq!(fields.0.get(slot), first + step * selection);
            });
            assert_eq!(saves, 1);
        }
    }
    for (tab, row, slot) in [
        (2, 3, at::extraParagraphSpacing),
        (3, 0, at::focusReadingEnabled),
        (3, 1, at::hyphenationEnabled),
        (3, 2, at::embeddedStyle),
        (3, 3, at::textAntiAliasing),
    ] {
        let mut state = Text::new(tab, 0, 0, 1, 1, 0);
        state.publisher_enabled = 1;
        for expected in [1, 0] {
            let edit = state.edit(row, fields.sample());
            let mut attempts = 0;
            // The save callback cannot undo the in-memory change on write failure.
            fields.commit(edit, 0, || {
                assert_eq!(fields.0.get(slot), expected);
                attempts += 1;
            });
            assert_eq!(attempts, 1);
            assert_eq!(fields.0.get(slot), expected);
        }
    }
}
