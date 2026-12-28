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
