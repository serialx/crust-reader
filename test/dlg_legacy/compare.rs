// SAFETY(unsafe_code): The frozen reference reads the payload and fills a caller-sized packed matrix.
mod decode;
mod qr_host;
use qr_host as abi;
use qr_host as resources;
use qr_host::*;
use std::sync::atomic::Ordering::Relaxed;
#[path = "../../rust/crates/xp-ffi/src/app/qr.rs"]
mod qr;
use xp_core::assets::{qr::Version, qr_bitmap_plan};

unsafe extern "C" {
    safe fn failure_bytes() -> usize;
    fn reference(data: *const u8, n: u32, version: u8, bitmap: *mut u8) -> usize;
}

fn frozen(payload: &[u8], v: u8) -> (Vec<u8>, usize) {
    let mut expected = vec![0xa5; Version::new(v).unwrap().bitmap()];
    // SAFETY: the bitmap fits this version and payload stays live for the call.
    let used = unsafe {
        reference(
            payload.as_ptr(),
            payload.len() as u32,
            v,
            expected.as_mut_ptr(),
        )
    };
    (expected, used)
}

fn compare(text: &[u8], version: u8, old: u8) {
    let (payload, v, n) = qr_bitmap_plan(text);
    assert_eq!(version, v);
    let code = Version::new(v).unwrap();
    assert_eq!(n, code.bitmap());
    let (expected, used) = frozen(payload, v);
    let mut actual = vec![0xa5; n];
    let mut work = vec![0xa5; code.scratch()];
    assert_eq!(used as usize, work.len());
    assert!(code
        .encode(payload, &mut actual[..n - 1], &mut work)
        .is_none());
    assert!(code.encode(payload, &mut actual, &mut work[1..]).is_none());
    REQUEST.store(0, Relaxed);
    assert!(!qr::fill(&RESOURCES, payload, v, None, n));
    assert_eq!(failure_bytes(), n);
    assert_eq!(REQUEST.load(Relaxed), 0);
    let mut bitmap = Buffer::new(n);
    REFUSE.store(true, Relaxed);
    assert!(!qr::fill(&RESOURCES, payload, v, Some(&mut bitmap), n));
    assert_eq!(failure_bytes(), used);
    REFUSE.store(false, Relaxed);
    assert!(qr::fill(&RESOURCES, payload, v, Some(&mut bitmap), n));
    assert_eq!(REQUEST.load(Relaxed), used);
    let mut actual = bitmap.take();
    assert!(
        expected == actual,
        "matrix mismatch at length {} version {v}",
        text.len()
    );
    assert_eq!(
        decode::decode(&actual, v).as_deref(),
        Some(payload),
        "length {} v{v}",
        payload.len()
    );
    if old != version {
        let (legacy, _) = frozen(payload, old);
        assert!(decode::decode(&legacy, old).is_none());
    }
    actual[n / 2] ^= 4;
    assert!(expected != actual);
}
fn main() {
    let fixtures = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    let mut rest = fixtures.as_slice();
    let mut cases = 0;
    let mut repaired = 0;
    while !rest.is_empty() {
        let version = rest[0];
        let len = u32::from_le_bytes(rest[1..5].try_into().unwrap()) as usize;
        let (text, tail) = rest[5..].split_at(len);
        let (payload, v, n) = qr_bitmap_plan(text);
        let old_n = Version::new(version).unwrap().bitmap();
        let (frozen, next) = tail.split_at(old_n);
        rest = next;
        if decode::decode(frozen, version).is_none() {
            assert_eq!(v, byte_version(payload.len()));
            assert_ne!(v, version);
            repaired += 1;
        } else {
            assert_eq!(version, v);
        }
        let code = Version::new(v).unwrap();
        let mut actual = vec![0; n];
        code.encode(payload, &mut actual, &mut vec![0; code.scratch()])
            .unwrap();
        if version == v {
            assert_eq!(actual, frozen);
        }
        assert_eq!(decode::decode(&actual, v).as_deref(), Some(payload));
        cases += 1;
    }
    assert_eq!((cases, repaired), (97, 24));
    println!("{cases} public app goldens, {repaired} repaired");
    let mut promoted = 0;
    for alphabet in [
        b"0123456789".as_slice(),
        b"AZ09  $%*+-./:XYZ",
        b"z:\x81\xfe/?ab",
    ] {
        let text: Vec<u8> = alphabet.iter().copied().cycle().take(2954).collect();
        for n in 0..=text.len() {
            let old = match n {
                0..=114 => 4,
                115..=395 => 10,
                396..=1066 => 20,
                1067..=2110 => 30,
                _ => 40,
            };
            let version = if alphabet[0] == b'z' {
                byte_version(n)
            } else {
                old
            };
            promoted += usize::from(version != old);
            compare(&text[..n], version, old);
        }
    }
    compare(b"ab\0cd", 4, 4);
    assert_eq!(promoted, 746);
    println!("8866 matrices decoded and matched C at the selected version, {promoted} repaired");
    for (index, expected) in [(78, 4), (79, 10)] {
        let mut text = [b'x'; 114];
        text[index] = 0;
        compare(&text, expected, 4);
    }
    let mut mixed = [b'1'; 114];
    mixed[113] = b'a';
    compare(&mixed, 10, 4);
}

fn byte_version(n: usize) -> u8 {
    match n {
        0..=78 => 4,
        79..=271 => 10,
        272..=858 => 20,
        859..=1732 => 30,
        _ => 40,
    }
}
