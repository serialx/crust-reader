mod qr_host;
use qr_host as abi;
use qr_host as resources;
use qr_host::*;
use std::sync::atomic::Ordering::Relaxed;
#[path = "../../rust/crates/xp-ffi/src/app/qr.rs"]
mod qr;
struct App {
    resources: &'static Resources,
}
fn app() -> Option<App> {
    Some(App {
        resources: &RESOURCES,
    })
}
#[no_mangle]
extern "C" fn xp_qr_bitmap_failure(n: usize) {
    LOGGED.store(n, Relaxed);
}
#[no_mangle]
extern "C" fn xp_qr_scratch_failure(n: usize) {
    LOGGED.store(n, Relaxed);
}
use xp_core::assets::{qr::Version, qr_bitmap_plan};

extern "C" {
    fn reference(data: *const u8, n: u32, version: u8, bitmap: *mut u8) -> usize;
}

fn compare(text: &[u8], version: u8) {
    let (payload, v, n) = qr_bitmap_plan(text);
    assert_eq!(version, v);
    let code = Version::new(v).unwrap();
    assert_eq!(n, code.bitmap());
    let mut expected = vec![0xa5; n];
    let mut actual = vec![0xa5; n];
    let mut work = vec![0xa5; code.scratch()];
    // SAFETY: each version has n output bytes and payload stays live for the call.
    let used = unsafe {
        reference(
            payload.as_ptr(),
            payload.len() as u32,
            v,
            expected.as_mut_ptr(),
        )
    };
    assert_eq!(used as usize, work.len());
    assert!(code
        .encode(payload, &mut actual[..n - 1], &mut work)
        .is_none());
    assert!(code.encode(payload, &mut actual, &mut work[1..]).is_none());
    REQUEST.store(0, Relaxed);
    assert!(!qr::fill(&RESOURCES, payload, v, None, n));
    assert_eq!(LOGGED.load(Relaxed), n);
    assert_eq!(REQUEST.load(Relaxed), 0);
    let mut bitmap = Buffer::new(n);
    REFUSE.store(true, Relaxed);
    assert!(!qr::fill(&RESOURCES, payload, v, Some(&mut bitmap), n));
    assert_eq!(LOGGED.load(Relaxed), used);
    REFUSE.store(false, Relaxed);
    assert!(qr::fill(&RESOURCES, payload, v, Some(&mut bitmap), n));
    assert_eq!(REQUEST.load(Relaxed), used);
    let mut actual = bitmap.take();
    assert!(
        expected == actual,
        "matrix mismatch at length {} version {v}",
        text.len()
    );
    actual[n / 2] ^= 4;
    assert!(expected != actual);
}
fn main() {
    let fixtures = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    let mut rest = fixtures.as_slice();
    let mut cases = 0;
    while !rest.is_empty() {
        let version = rest[0];
        let len = u32::from_le_bytes(rest[1..5].try_into().unwrap()) as usize;
        let (text, tail) = rest[5..].split_at(len);
        let (payload, v, n) = qr_bitmap_plan(text);
        assert_eq!(version, v);
        let code = Version::new(v).unwrap();
        let mut actual = vec![0; n];
        code.encode(payload, &mut actual, &mut vec![0; code.scratch()])
            .unwrap();
        assert!(actual == tail[..n]);
        rest = &tail[n..];
        cases += 1;
    }
    assert!(cases > 0);
    println!("{cases} public app goldens matched");
    for alphabet in [
        b"0123456789".as_slice(),
        b"AZ09  $%*+-./:XYZ",
        b"z:\x81\xfe/?ab",
    ] {
        let text: Vec<u8> = alphabet.iter().copied().cycle().take(2954).collect();
        for n in 0..=text.len() {
            compare(
                &text[..n],
                match n {
                    0..=114 => 4,
                    115..=395 => 10,
                    396..=1066 => 20,
                    1067..=2110 => 30,
                    _ => 40,
                },
            );
        }
    }
    compare(b"ab\0cd", 4);
    println!("8866 complete matrices and scratch sizes matched");
}
