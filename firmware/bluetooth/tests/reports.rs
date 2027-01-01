use crust_bluetooth::{Layout, Reports};

#[test]
fn boot_and_compact_no_repeats() {
    for data in [&[2, 0, 79, 0, 0, 0, 0, 0][..], &[2, 79, 0, 0, 0, 0, 0]] {
        let mut r = Reports::new(Layout::parse(&[5, 7]));
        r.ingest(3, data, u32::MAX - 10);
        r.ingest(3, data, 20);
        let k = r.key().unwrap();
        assert_eq!((k.mods, k.keycode), (2, 79));
        assert!(r.key().is_none());
        assert!(r.edge().unwrap().pressed);
        r.poll(170);
        assert!(r.edge().is_none());
        r.poll(171);
        let up = r.edge().unwrap();
        assert_eq!((up.id, up.value, up.pressed, up.at_ms), (3, 79, false, 20));
        r.ingest(3, data, 172);
        assert_eq!(r.key().unwrap().keycode, 79);
    }
}

#[test]
fn bare_slots_and_malformed_maps() {
    let map = [5, 7, 0x85, 3, 0x75, 16, 0x95, 4, 0x81, 0];
    for n in 0..=map.len() {
        let mut r = Reports::new(Layout::parse(&map[..n]));
        r.ingest(3, &[80, 0, 0, 0, 0, 0, 0, 0], 3);
        assert_eq!(r.key().map(|k| k.keycode), (n == map.len()).then_some(80));
    }
    let mut r = Reports::new(Layout::parse(&map));
    r.ingest(3, &[80, 1, 0, 0, 0, 0, 0, 0], 3);
    assert!(r.key().is_none());
}

#[test]
fn learned_rest_consumer_and_axis() {
    let mut r = Reports::new(Layout::parse(&[5, 12]));
    r.ingest(4, &[0x12, 0], 1);
    r.ingest(4, &[0x13, 0], 2);
    r.ingest(4, &[0x12, 0], 3);
    assert!(r.edge().unwrap().pressed);
    assert!(r.edge().unwrap().was_rest);
    assert_eq!(r.edge().unwrap().value, 0x13);
    assert!(!r.edge().unwrap().pressed);
    assert_eq!(r.key().unwrap().keycode, 0x12);
    assert_eq!(r.key().unwrap().keycode, 0x13);
    assert!(r.key().is_none());
    let mut r = Reports::default();
    r.ingest(1, &[0x13, 0xd0, 7, 0xd0, 7], 1);
    assert!(r.key().is_none());
    r.ingest(1, &[0x12, 0xd0, 7, 0x84, 3], 2);
    let e = r.edge().unwrap();
    assert_eq!((e.id, e.index, e.value), (255, 255, 0x43));
    assert!(!r.edge().unwrap().pressed);
}

#[test]
fn overflow_never_orphans_a_release() {
    let mut r = Reports::default();
    for i in 0..24 {
        r.ingest(0, &[], i);
        r.ingest(0, &[7, 0, 0, 78, 0, 0, 0, 0, 0], i);
        r.ingest(0, &[7, 0, 0, 0, 0, 0, 0, 0, 0], i);
    }
    for _ in 0..8 {
        let e = r.edge().unwrap();
        assert_eq!((e.id, e.index, e.pressed), (7, 2, true));
        assert!(!r.edge().unwrap().pressed);
    }
    assert!(r.edge().is_none());
    assert_eq!(core::iter::from_fn(|| r.key()).count(), 15);
}
