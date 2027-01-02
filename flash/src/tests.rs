use crate::{
    Error, Settings, Vcom,
    format::*,
    nvs::{PAGES, Store},
};
use embedded_storage::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashErrorKind, ReadNorFlash,
};
use std::{fs, path::PathBuf, vec, vec::Vec};

#[derive(Clone)]
pub struct Model {
    pub bytes: Vec<u8>,
    pub writes: usize,
    pub cut: usize,
}

impl Model {
    pub fn new(size: usize) -> Self {
        Self {
            bytes: vec![255; size],
            writes: 0,
            cut: usize::MAX,
        }
    }
    fn changed(&mut self) -> Result<(), NorFlashErrorKind> {
        self.writes += 1;
        if self.writes == self.cut {
            Err(NorFlashErrorKind::Other)
        } else {
            Ok(())
        }
    }
}

impl ErrorType for Model {
    type Error = NorFlashErrorKind;
}
impl ReadNorFlash for Model {
    const READ_SIZE: usize = 1;
    fn capacity(&self) -> usize {
        self.bytes.len()
    }
    fn read(&mut self, pos: u32, buf: &mut [u8]) -> Result<(), Self::Error> {
        assert!(self.writes < self.cut);
        buf.copy_from_slice(&self.bytes[pos as usize..][..buf.len()]);
        Ok(())
    }
}
impl NorFlash for Model {
    const ERASE_SIZE: usize = 4096;
    const WRITE_SIZE: usize = 4;
    fn write(&mut self, pos: u32, buf: &[u8]) -> Result<(), Self::Error> {
        assert!(self.writes < self.cut && pos.is_multiple_of(4) && buf.len().is_multiple_of(4));
        for (old, &new) in self.bytes[pos as usize..][..buf.len()].iter_mut().zip(buf) {
            assert_eq!(*old & new, new, "NOR programming set a bit");
            *old &= new;
        }
        self.changed()
    }
    fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        assert!(self.writes < self.cut && from.is_multiple_of(4096) && to.is_multiple_of(4096));
        self.bytes[from as usize..to as usize].fill(255);
        self.changed()
    }
}
impl MultiwriteNorFlash for Model {}

fn blank() -> Model {
    Model::new(if cfg!(feature = "picco-nvs") {
        0xc000
    } else {
        0x5000
    })
}

fn cut_each(
    start: &Model,
    change: impl Fn(&mut Model) -> crate::Result<()>,
    check: impl Fn(&mut Model),
) {
    let mut complete = start.clone();
    change(&mut complete).unwrap();
    assert!(complete.writes > start.writes);
    for cut in start.writes + 1..=complete.writes {
        let mut model = start.clone();
        model.cut = cut;
        assert_eq!(change(&mut model), Err(Error::Flash), "cut {cut}");
        model.cut = usize::MAX;
        check(&mut model);
    }
    std::println!("{} interrupted operations", complete.writes - start.writes);
    check(&mut complete);
}

fn load(flash: &mut Model, ns: &[u8], key: &[u8], kind: u8) -> Option<Vec<u8>> {
    let mut store = Store::open(flash).unwrap();
    let mut buf = vec![0; 0x5000];
    let size = store.get(ns, key, kind, &mut buf).unwrap()?;
    buf.truncate(size);
    Some(buf)
}

#[cfg(feature = "picco-nvs")]
#[test]
fn picco_reopens_the_last_stock_sector_after_each_interrupted_update() {
    // partitions_picco.csv:5. A used sector can be anywhere in the
    // twelve-sector store, including the last one after collection.
    let mut flash = Model::new(0xc000);
    Settings(&mut flash).raise_clock_floor(41).unwrap();
    flash.bytes.copy_within(..4096, 0xb000);
    flash.bytes[..4096].fill(255);
    assert_eq!(Settings(&mut flash).clock_floor(), Ok(Some(41)));
    cut_each(
        &flash,
        |f| Settings(f).raise_clock_floor(42),
        |f| {
            assert!(matches!(Settings(&mut *f).clock_floor(), Ok(Some(41 | 42))));
            assert!(f.bytes[..0xb000].iter().all(|byte| *byte == 255));
        },
    );
    Settings(&mut flash).raise_clock_floor(42).unwrap();
    assert_eq!(Settings(&mut flash).clock_floor(), Ok(Some(42)));
    for size in [0x5000, 0xb000, 0xd000] {
        let mut wrong = Model::new(size);
        assert_eq!(
            Settings(&mut wrong).raise_clock_floor(1),
            Err(Error::Layout)
        );
        assert_eq!(wrong.writes, 0);
    }
}

#[test]
fn all_types_and_power_cuts() {
    for (kind, old, new) in [
        (U8, vec![2], vec![1]),
        (0x11, vec![127], vec![128]),
        (2, vec![42; 2], vec![4; 2]),
        (0x12, vec![7; 2], vec![255; 2]),
        (U32, vec![12; 4], vec![255; 4]),
        (0x14, vec![0; 4], vec![128; 4]),
        (8, vec![67; 8], vec![229; 8]),
        (I64, vec![0; 8], vec![225; 8]),
        (STRING, b"old\0".to_vec(), [&[97; 92][..], &[0]].concat()),
        (LEGACY, vec![3; 55], vec![4; 128]),
        (INDEX, vec![7; 312], vec![255; 4200]),
        (INDEX, vec![0; 32], vec![]),
    ] {
        let set = |f: &mut Model, value: &[u8]| Store::open(f)?.set(b"a", b"b", kind, value);
        let get = |f: &mut Model| load(f, b"a", b"b", kind);
        let mut base = blank();
        cut_each(
            &base,
            |m| set(m, &old),
            |m| assert!(get(m).is_none_or(|b| b == old)),
        );
        set(&mut base, &old).unwrap();
        assert_eq!(get(&mut base), Some(old.clone()));
        cut_each(
            &base,
            |m| set(m, &new),
            |m| {
                let bytes = get(m).unwrap();
                assert!(bytes == old || bytes == new);
                set(m, &old).unwrap();
                assert_eq!(get(m), Some(old.clone()));
            },
        );
        set(&mut base, &new).unwrap();
        assert_eq!(get(&mut base), Some(new.clone()));
        cut_each(
            &base,
            |m| Store::open(m)?.remove(b"a", b"b"),
            |m| {
                assert!(get(m).is_none_or(|b| b == new));
            },
        );
    }
}

#[test]
fn blob_publication_at_bitmap_boundaries() {
    for (end, len) in [(15, 0), (14, 32), (13, 33), (30, 32), (110, 32), (123, 32)] {
        let mut flash = blank();
        let mut store = Store::open(&mut flash).unwrap();
        store.set(b"a", b"b", INDEX, &[9; 16]).unwrap();
        for n in 4..end {
            store.set(b"a", b"counter", U8, &[n]).unwrap();
        }
        let value = vec![17; len];
        cut_each(
            &flash,
            |m| Store::open(m)?.set(b"a", b"b", INDEX, &value),
            |m| {
                let got = load(m, b"a", b"b", INDEX).unwrap();
                assert!(got == [9; 16] || got == value);
            },
        );
        Store::open(&mut flash)
            .unwrap()
            .set(b"a", b"b", INDEX, &value)
            .unwrap();
        let status = |slot: usize| (flash.bytes[32 + slot / 4] >> (slot % 4 * 2)) & 3;
        let first = end as usize + usize::from(end != 123);
        let last = first + len.div_ceil(32);
        assert_eq!(status(last), WRITTEN);
        assert_eq!(status(last + 1), ERASED);
        assert_eq!(last / 16, (last + 1) / 16);
        assert_eq!(load(&mut flash, b"a", b"b", INDEX), Some(value));
    }
}

#[test]
fn collection_between_blob_data_and_index() {
    let mut flash = blank();
    let mut db = Store::open(&mut flash).unwrap();
    for n in 0..PAGES as u8 - 2 {
        db.set(b"a", &[b'h' + n], INDEX, &[10; 2992]).unwrap();
        for i in 0..(30 - u8::from(n == 0)) {
            db.set(b"a", b"counter", U8, &[i]).unwrap();
        }
    }
    db.set(b"a", b"b", INDEX, &[9; 16]).unwrap();
    for i in 0..120 {
        db.set(b"a", b"counter", U8, &[i]).unwrap();
    }
    cut_each(
        &flash,
        |m| Store::open(m)?.set(b"a", b"b", INDEX, &[17; 32]),
        |m| {
            // After compaction but before publishing the new index, the
            // second chunk cannot be the final written row on an active
            // page (IDF's CHUNK_ANY recovery would erase the first one).
            let spare = (PAGES - 1) * 4096;
            let page = &m.bytes[spare..];
            if m.bytes[spare - 4096..spare].iter().all(|b| *b == 255)
                && word(page) == ACTIVE
                && page[33] & 15 == 10
                && page[64 + 4 * 32 + 1] == DATA
                && page[64 + 4 * 32 + 3] == 128
                && page[32] & 15 == 10
            {
                assert_eq!(page[33] & 0x30, 0);
            }
            let got = load(m, b"a", b"b", INDEX).unwrap();
            assert!(got == [9; 16] || got == [17; 32]);
        },
    );
}

#[test]
fn typed_settings_and_vcom_backup() {
    let mut flash = blank();
    let mut s = Settings(&mut flash);
    assert_eq!(s.screen_type(), Ok(None));
    assert_eq!(s.device_override(), Ok(None));
    assert_eq!(s.power_profile(), Ok(None));
    s.cache_device(2).unwrap();
    assert_eq!(s.detected_device(), Ok(Some(2)));
    s.provision(&[77; 32]).unwrap();
    assert_eq!(s.provision(&[19; 32]), Err(Error::AlreadySet));
    s.raise_clock_floor(456).unwrap();
    s.raise_clock_floor(44).unwrap();
    assert_eq!(s.clock_floor(), Ok(Some(456)));
    let a = Vcom {
        count: 2,
        readings: [12, 11, 0],
    };
    let b = Vcom {
        count: 3,
        readings: [13, 12, 11],
    };
    s.save_vcom(a).unwrap();
    assert_eq!(s.save_vcom(Vcom { count: 4, ..a }), Err(Error::Length));
    cut_each(
        &flash,
        |m| Settings(m).save_vcom(b),
        |m| {
            let mut settings = Settings(m);
            assert!(matches!(settings.vcom().unwrap(), Some(v) if v==a || v==b));
            assert_eq!(settings.device_secret(), Ok(Some([77; 32])));
            settings.save_vcom(b).unwrap();
            assert_eq!(settings.vcom(), Ok(Some(b)));
        },
    );
}

#[test]
fn foreign_item_keeps_all_rows_and_never_becomes_an_application_setting() {
    let mut flash = blank();
    let mut store = Store::open(&mut flash).unwrap();
    store.set(b"vendor", b"opaque", 0x75, &[42; 40]).unwrap();
    let saved = flash.bytes[96..192].to_vec();
    Settings::new(&mut flash).cache_device(2).unwrap();
    assert_eq!(
        Store::open(&mut flash)
            .unwrap()
            .get(b"vendor", b"opaque", U8, &mut [0]),
        Err(Error::WrongType)
    );
    assert_eq!(&flash.bytes[96..192], &saved);
    assert_eq!(flash.bytes[32], 0xaa);
}

#[test]
fn invalid_vcom_history_and_backup_match_the_sdk() {
    for data in [&[1, 2][..], &[4, 3, 2, 1], &[5, 4, 3, 2, 1]] {
        let mut flash = blank();
        Store::open(&mut flash)
            .unwrap()
            .set(b"freeink_epd", b"vcom_hist", INDEX, data)
            .unwrap();
        assert_eq!(Settings(&mut flash).vcom(), Ok(None));
        Store::open(&mut flash)
            .unwrap()
            .set(b"freeink_epd", b"vcom_prev", U32, &[4, 3, 2, 1])
            .unwrap();
        assert_eq!(Settings(&mut flash).vcom(), Err(Error::Corrupt));
    }
}

#[cfg(feature = "sector-test")]
#[test]
fn device_test_refuses_collisions_and_removes_its_own_keys() {
    let mut flash = blank();
    assert_eq!(crate::test_entry(&mut flash), Err(Error::Full));
    Settings(&mut flash).cache_device(2).unwrap();
    crate::test_entry(&mut flash).unwrap();
    crate::test_entry(&mut flash).unwrap();
    assert_eq!(Settings(&mut flash).detected_device(), Ok(Some(2)));
    Store::open(&mut flash)
        .unwrap()
        .set(b"flash_probe", b"roundtrip", U8, &[7])
        .unwrap();
    let before = flash.bytes.clone();
    assert_eq!(crate::test_entry(&mut flash), Err(Error::AlreadySet));
    assert_eq!(before, flash.bytes);
}

#[test]
fn move_with_one_spare_preserves_foreign_rows_and_recovers_at_every_step() {
    let mut flash = blank();
    let mut store = Store::open(&mut flash).unwrap();
    let foreign = [0xa7; 127];
    store.set(b"other", b"key", INDEX, &foreign).unwrap();
    // Retain a different live record on every page. Force collection of the
    // first page, so that the foreign blob actually moves.
    for i in 0..PAGES as u8 - 1 {
        if i != 0 {
            store.set(b"other", &[b'0' + i], INDEX, &[i; 256]).unwrap();
        }
        let used = if i == 0 { 7 } else { 10 };
        for n in 0..SLOTS - used {
            store.set(b"other", b"value", U8, &[n as u8]).unwrap();
        }
    }
    let old = load(&mut flash, b"other", b"value", U8).unwrap();
    let set = |f: &mut Model| Store::open(f)?.set(b"other", b"value", U8, &[239]);
    cut_each(&flash, set, |f| {
        let v = load(f, b"other", b"value", U8).unwrap();
        assert!(v == old || v == [239]);
        assert_eq!(load(f, b"other", b"key", INDEX).unwrap(), foreign);
        for i in 1..PAGES as u8 - 1 {
            assert_eq!(load(f, b"other", &[b'0' + i], INDEX).unwrap(), [i; 256]);
        }
        set(f).unwrap();
        assert_eq!(load(f, b"other", b"value", U8).unwrap(), [239]);
    });
    set(&mut flash).unwrap();
    assert!(flash.bytes[..4096].iter().all(|&x| x == 255));
}

#[test]
fn full_pages_and_corruption_are_bounded() {
    let mut flash = blank();
    let mut db = Store::open(&mut flash).unwrap();
    let keys = (PAGES - 1) * SLOTS - 1;
    for i in 0..keys {
        db.set(b"x", std::format!("k{i}").as_bytes(), U8, &[9])
            .unwrap();
    }
    assert_eq!(db.set(b"x", b"overflow", U8, &[3]), Err(Error::Full));
    let last = std::format!("k{}", keys - 1);
    assert_eq!(load(&mut flash, b"x", last.as_bytes(), U8), Some(vec![9]));
    assert_eq!(load(&mut flash, b"x", b"k0", U8), Some(vec![9]));
    assert_eq!(Settings(Model::new(4096)).clock_floor(), Err(Error::Layout));
    let mut flash = blank();
    Settings(&mut flash).provision(&[9; 32]).unwrap();
    flash.bytes[128] ^= 1;
    assert_eq!(Settings(&mut flash).device_secret(), Err(Error::Corrupt));
    assert_eq!(
        Settings(&mut flash).provision(&[1; 32]),
        Err(Error::Corrupt)
    );
    flash.bytes[128] ^= 1;
    // Unsupported page versions must not trigger an automatic reformat.
    flash.bytes[8] = 0xfd;
    let sum = crc(&flash.bytes[4..28]);
    flash.bytes[28..32].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(Settings(&mut flash).device_secret(), Err(Error::Version));
    for state in [0u32, 0xfffffff0, 0xffffffff, ACTIVE, FULL] {
        let mut broken = blank();
        broken.bytes[..4].copy_from_slice(&state.to_le_bytes());
        Settings(&mut broken).cache_device(2).unwrap();
        assert_eq!(Settings(&mut broken).detected_device(), Ok(Some(2)));
    }
}

#[test]
fn bad_header_crc_states_and_limits() {
    let mut f = blank();
    Settings(&mut f).cache_device(2).unwrap();
    for state in [0, 1, 3] {
        let mut bad = f.clone();
        bad.bytes[32] = (bad.bytes[32] & !12) | (state << 2);
        assert_eq!(Settings(&mut bad).detected_device(), Ok(None));
        Settings(&mut bad).cache_device(1).unwrap();
        assert_eq!(Settings(&mut bad).detected_device(), Ok(Some(1)));
    }
    f.bytes[100] ^= 1;
    assert_eq!(Settings(&mut f).detected_device(), Ok(None));
    let mut db = Store::open(&mut f).unwrap();
    assert_eq!(
        db.set(b"x", b"0123456789abcdef", U8, &[0]),
        Err(Error::Length)
    );
    assert_eq!(
        db.set(b"x", b"text", STRING, &[0; 4001]),
        Err(Error::Length)
    );
    db.set(b"x", b"id", U32, &[0; 4]).unwrap();
    assert_eq!(
        db.get(b"x", b"id", INDEX, &mut [0; 4]),
        Err(Error::WrongType)
    );
    assert_eq!(db.get(b"x", b"id", U32, &mut [0; 3]), Err(Error::Length));
}

#[test]
#[ignore = "run by tests/idf.py with ESP-IDF's generator and parser"]
fn idf_interchange() {
    let path = PathBuf::from(std::env::var_os("NVS_FIXTURES").unwrap());
    let mut fixture = blank();
    let legacy = fs::read(path.join("legacy.bin")).unwrap();
    fixture.bytes[..legacy.len()].copy_from_slice(&legacy);
    assert_eq!(
        load(&mut fixture, b"dummyNamespace", b"dummyI8Key", 0x11),
        Some(vec![128])
    );
    assert_eq!(
        load(&mut fixture, b"dummyNamespace", b"dummyBase64Key", INDEX).unwrap(),
        b"123abc"
    );
    let data = fs::read(path.join("data.bin")).unwrap();
    let mut generated = blank();
    generated.bytes = fs::read(path.join("idf.bin")).unwrap();
    assert_eq!(
        load(&mut generated, b"fixture", b"blob", INDEX).unwrap(),
        data
    );
    assert_eq!(
        load(&mut generated, b"fixture", b"name", STRING).unwrap(),
        b"reader\0"
    );
    let mut new = blank();
    let mut writer = Store::open(&mut new).unwrap();
    for (kind, value) in [
        (1, 255i64),
        (0x11, -128),
        (2, 65000),
        (0x12, -500),
        (4, 123456),
        (0x14, -7),
        (8, 456789),
        (0x18, -1234567890),
    ] {
        let key = std::format!("t{kind}");
        let bytes = &value.to_le_bytes()[..width(kind).unwrap()];
        assert_eq!(
            load(&mut generated, b"fixture", key.as_bytes(), kind).unwrap(),
            bytes
        );
        writer.set(b"fixture", key.as_bytes(), kind, bytes).unwrap();
    }
    writer
        .set(b"fixture", b"name", STRING, b"reader\0")
        .unwrap();
    writer.set(b"fixture", b"blob", INDEX, &data).unwrap();
    fs::write(path.join("rust.bin"), &new.bytes).unwrap();
    generated.bytes[128] ^= 1;
    assert_ne!(
        load(&mut generated, b"fixture", b"t17", 0x11),
        Some(vec![128])
    );
}

#[test]
fn keyboard_table_preserves_other_hosts_on_interrupted_replacement() {
    let mut flash = blank();
    let mut db = Store::open(&mut flash).unwrap();
    db.set(b"nimble_bond", b"peer_sec_1", INDEX, &[1; 88])
        .unwrap();
    // Preferences stores the count and a packed array of 51-byte peers.
    db.set(b"freeink-hid", b"n", U8, &[1]).unwrap();
    db.set(b"freeink-hid", b"b", INDEX, &[2; 51]).unwrap();
    let mut settings = Settings(&mut flash);
    assert_eq!(settings.keyboard_bonds::<361>(), Ok(None));
    settings.save_keyboard_bonds(&[3; 361]).unwrap();
    assert_eq!(settings.keyboard_bonds::<32>(), Err(Error::Length));
    cut_each(
        &flash,
        |f| Settings(f).save_keyboard_bonds(&[4; 361]),
        |f| {
            let current = Settings(&mut *f).keyboard_bonds::<361>().unwrap().unwrap();
            assert!(current == [3; 361] || current == [4; 361]);
            let mut db = Store::open(f).unwrap();
            let mut bytes = [0; 88];
            db.get(b"nimble_bond", b"peer_sec_1", INDEX, &mut bytes)
                .unwrap();
            assert_eq!(bytes, [1; 88]);
            db.get(b"freeink-hid", b"n", U8, &mut bytes[..1]).unwrap();
            assert_eq!(bytes[0], 1);
            db.get(b"freeink-hid", b"b", INDEX, &mut bytes[..51])
                .unwrap();
            assert_eq!(bytes[..51], [2; 51]);
        },
    );
}
