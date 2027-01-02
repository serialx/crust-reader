use super::*;
use crate::tests::Model;
use embassy_futures::block_on;
use sha2::{Digest, Sha256};
use std::{vec, vec::Vec};

struct Board {
    app: Model,
    data: Model,
    running: Slot,
    target: Target,
}

impl Device for Board {
    fn running(&self) -> Slot {
        self.running
    }
    fn target(&self) -> Target {
        self.target
    }
    fn inactive(&mut self) -> Result<impl NorFlash> {
        Ok(&mut self.app)
    }
    fn otadata(&mut self) -> Result<impl NorFlash> {
        Ok(&mut self.data)
    }
}

fn board() -> Board {
    let mut data = Model::new(2 * BLOCK);
    Selection::new(0, 1, VALID).commit(&mut data).unwrap();
    Board {
        app: Model::new(SLOT_SIZE),
        data,
        running: Slot::First,
        target: Target::xteink(3),
    }
}

fn image(tag: &[u8], digest: bool) -> Vec<u8> {
    let mut bytes = vec![0; 65536];
    bytes[..2].copy_from_slice(&[0xe9, 1]);
    bytes[12] = 5;
    bytes[23] = u8::from(digest);
    bytes[28..32].copy_from_slice(&(65536u32 - 32 - 16).to_le_bytes());
    let start = 32 + BLOCK - 5;
    bytes[start..start + tag.len()].copy_from_slice(tag);
    bytes[65535] = bytes[32..65520].iter().fold(0xef, |s, b| s ^ b);
    if digest {
        bytes.extend_from_slice(&Sha256::digest(&bytes));
    }
    bytes
}

fn write(b: &mut Board, bytes: &[u8]) -> Result<Slot> {
    block_on(install(
        b,
        &mut &*bytes,
        bytes.len(),
        &mut [0; BLOCK],
        |_| {},
    ))
    .map_err(|e| match e {
        UpdateError::Image(i) => i,
        UpdateError::Source(_) => Error::Length,
    })
}

#[test]
#[ignore = "set FLASH_PRODUCT_BIN to a local C3 application binary"]
fn published_return() {
    let mut bytes = std::fs::read(std::env::var_os("FLASH_PRODUCT_BIN").unwrap()).unwrap();
    let mut b = board();
    assert_eq!(write(&mut b, &bytes), Ok(Slot::Second));
    assert_eq!(b.app.bytes[..bytes.len()], bytes);
    let mut b = board();
    *bytes.last_mut().unwrap() ^= 1;
    assert_eq!(write(&mut b, &bytes), Err(Error::Digest));
    assert_eq!(b.app.bytes[..4], [255; 4]);
    assert_eq!(Selection::read(&mut b.data, b.running).unwrap().seq(), 1);
}

#[test]
fn both_slots_confirm_and_aborted_selectors() {
    let mut b = board();
    let body = image(b"CROSSPOINT-BOARD-V1:x4;", true);
    assert_eq!(write(&mut b, &body), Ok(Slot::Second));
    assert_eq!(b.app.bytes[..body.len()], body);
    assert_eq!(confirm(&mut b), Err(Error::BootSelection)); // not rebooted
    b.running = Slot::Second;
    assert_eq!(write(&mut b, &body), Err(Error::Unconfirmed));
    Selection::new(SECTOR, 2, PENDING)
        .commit(&mut b.data)
        .unwrap();
    confirm(&mut b).unwrap();
    let count = b.data.writes;
    confirm(&mut b).unwrap();
    assert_eq!(b.data.writes, count);
    assert_eq!(
        Selection::read(&mut b.data, b.running).unwrap().state(),
        VALID
    );
    assert_eq!(write(&mut b, &image(b"untagged", false)), Ok(Slot::First));
    for state in [ABORTED, INVALID] {
        Selection::new(0, 3, state).commit(&mut b.data).unwrap();
        assert_eq!(Selection::read(&mut b.data, b.running).unwrap().seq(), 2);
    }
    Selection::new(0, 3, VALID).commit(&mut b.data).unwrap();
    b.data.bytes[28] ^= 1;
    assert_eq!(Selection::read(&mut b.data, b.running).unwrap().seq(), 2);
    b.data = Model::new(2 * BLOCK);
    assert_eq!(confirm(&mut b), Err(Error::BootSelection));
    b.running = Slot::First;
    assert_eq!(write(&mut b, &body), Ok(Slot::Second));
    Selection::new(0, u32::MAX - 1, VALID)
        .commit(&mut b.data)
        .unwrap();
    b.running = Slot::Second;
    assert_eq!(write(&mut b, &body), Err(Error::BootSelection));
}

#[test]
fn malformed_stream_never_selects_a_slot() {
    let mut b = board();
    let original = b.data.bytes.clone();
    let good = image(b"CROSSPOINT-BOARD-V1:x4;", true);
    for (index, err) in [
        (0, Error::Magic),
        (12, Error::Chip),
        (16, Error::Chip),
        (1, Error::Segments),
        (31, Error::Segments),
        (28, Error::Segments),
        (40, Error::Checksum),
        (65535, Error::Checksum),
        (65536, Error::Digest),
    ] {
        let mut bytes = good.clone();
        bytes[index] ^= 1;
        assert_eq!(write(&mut b, &bytes), Err(err));
        assert_eq!(b.data.bytes, original);
        assert_eq!(b.app.bytes[..4], [255; 4]);
    }
    assert_eq!(
        write(&mut b, &image(b"CROSSPOINT-BOARD-V1:other;", true)),
        Err(Error::Board)
    );
    assert_eq!(write(&mut b, &good[..300]), Err(Error::Length));
    assert_eq!(write(&mut b, &good[..65536]), Err(Error::Length));
    for bad in [good[..65520].to_vec(), [&good[..], &[0]].concat()] {
        let mut buffer = [0; BLOCK];
        assert!(
            block_on(validate(
                b.target(),
                &mut bad.as_slice(),
                good.len(),
                &mut buffer
            ))
            .is_err()
        );
    }
    assert_eq!(b.data.bytes, original);
}

#[test]
fn interrupted_install_keeps_a_bootable_selector() {
    let bytes = image(b"test", true);
    let mut complete = board();
    write(&mut complete, &bytes).unwrap();
    let mut b = board();
    for cut in 1..=complete.app.writes {
        b.app.writes = 0;
        b.app.cut = cut;
        assert_eq!(write(&mut b, &bytes), Err(Error::Flash));
        assert_eq!(Selection::read(&mut b.data, b.running).unwrap().seq(), 1);
    }
    for cut in 1..=2 {
        let mut b = board();
        b.data.cut = b.data.writes + cut;
        assert_eq!(write(&mut b, &bytes), Err(Error::Flash));
        b.data.cut = usize::MAX;
        let selected = if cut == 1 { Slot::First } else { Slot::Second };
        assert!(Selection::read(&mut b.data, selected).is_ok());
        assert_eq!(b.app.bytes[..bytes.len()], bytes);
    }
}

/// Exercise the real installer on the Mac for either a published release
/// directory or the output from firmware/build.py. Picco has no inactive
/// OTA slot, so only check its stream and identity.
#[test]
#[ignore = "set FLASH_PREVIEW_DIR to the local preview images"]
fn preview_images() {
    let dir = std::path::PathBuf::from(std::env::var_os("FLASH_PREVIEW_DIR").unwrap());
    for name in [
        "sticky",
        "ws397",
        "x4pro",
        "x4c",
        "metalio_eink4",
        "papermono",
        "eego_a4",
        "picco",
        "onepage",
    ] {
        let file = [
            dir.join(name).join("firmware.bin"),
            dir.join(std::format!("{name}.bin")),
            dir.join(std::format!("crust-2.1.0-crust.11-{name}.bin")),
        ]
        .into_iter()
        .find(|f| f.is_file())
        .expect("missing preview image");
        let bytes = std::fs::read(file).unwrap();
        let target = Target {
            chip: if name == "onepage" { 20 } else { 9 },
            revision: 0,
            board: name.as_bytes(),
        };
        let check = |t| block_on(validate(t, &mut &bytes[..], bytes.len(), &mut [0; BLOCK]));
        check(target).unwrap();
        assert!(matches!(
            check(Target {
                board: b"x4",
                ..target
            }),
            Err(UpdateError::Image(Error::Board))
        ));
        assert!(matches!(
            check(Target { chip: 5, ..target }),
            Err(UpdateError::Image(Error::Chip))
        ));
        if name == "picco" {
            continue;
        }
        let mut b = board();
        b.target = target;
        assert_eq!(write(&mut b, &bytes), Ok(Slot::Second));
        assert_eq!(b.app.bytes[..bytes.len()], bytes);
        assert_eq!(confirm(&mut b), Err(Error::BootSelection));
        b.running = Slot::Second;
        assert_eq!(Selection::read(&mut b.data, b.running).unwrap().seq(), 2);
    }
}
