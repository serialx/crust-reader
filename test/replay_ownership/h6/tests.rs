mod bands;
#[allow(dead_code)]
#[path = "../h4/loans.rs"]
mod loans;

use super::{Rows, Source};
use bands::*;
use loans::{Detached, Loan};

const X3: Panel = Panel {
    height: 528,
    stride: 99,
    forward: false,
};
const REVERSE: [(usize, usize); 7] = [
    (480, 48),
    (400, 80),
    (320, 80),
    (240, 80),
    (160, 80),
    (80, 80),
    (0, 80),
];

// One native frame at a time. step returns its strip until the next call.
// freeze transfers the plans to an independent H4 loan before deleting the frame.
extern "C" {
    fn start(invert: bool, wire: bool, pixel: bool, preview: bool, count: u32);
    fn step(y: u16, n: u16, wrong: bool, state: *mut u32) -> *const u8;
    fn freeze() -> *mut Detached;
    fn verify(expected: u32) -> bool;
}

struct Layer {
    id: u8,
    source: Option<Rows>,
    reads: usize,
}

impl Plan for Layer {
    fn replay(&mut self, first: usize, pixels: &mut [u8]) -> bool {
        self.reads += 1;
        if let Some(rows) = &mut self.source {
            let count = pixels.len() / usize::from(rows.stride);
            let Ok(bytes) = rows.paint(first as u16, count as u16) else {
                return false;
            };
            pixels.copy_from_slice(bytes);
        } else if self.id == 1 {
            pixels.iter_mut().for_each(|b| *b = b.wrapping_add(37));
        } else {
            pixels.iter_mut().for_each(|b| *b ^= 91);
        }
        true
    }
    fn signature(&self, seed: u32) -> u32 {
        (seed ^ u32::from(self.id)).wrapping_mul(16777619)
    }
    fn bytes(&self) -> usize {
        31 + usize::from(self.id)
    }
}

fn frame(panel: Panel, invert: bool) -> Frozen<Layer> {
    let layer = |id| Layer {
        id,
        source: (id == 0).then(|| Rows::new(panel.stride as u16)),
        reads: 0,
    };
    Frozen {
        panel,
        scratch: vec![0; panel.stride * ROWS].into(),
        plans: Plans {
            list: layer(0),
            popups: Box::new([layer(1), layer(2)]),
            invert,
            underlay: None,
        },
    }
}

fn compare(f: &mut Feed<Layer>, y: usize, n: usize, wrong: bool, success: bool) {
    let mut state = [0; 4];
    let native = unsafe { step(y as u16, n as u16, wrong, state.as_mut_ptr()) };
    assert_eq!(!native.is_null(), success);
    let dest = if wrong {
        f.frame.scratch.as_ptr().wrapping_add(1)
    } else {
        f.frame.scratch.as_ptr()
    };
    let result = f.read(dest, y, n);
    assert_eq!(
        result.is_ok(),
        success,
        "request {y}+{n} wrong scratch {wrong}"
    );
    if let Ok(bytes) = result {
        let expected = unsafe { std::slice::from_raw_parts(native, n * X3.stride) };
        assert!(bytes == expected, "wire bytes at {y}+{n}");
    }
    assert_eq!(
        [
            f.completed as u32,
            f.value,
            f.calls as u32,
            f.operations as u32
        ],
        state,
        "state at {y}+{n}"
    );
}

#[test]
fn native_replay() {
    assert!(X3.bands().eq(REVERSE));
    // The 48-row first read fits, but the next 80 rows must fit too.
    let mut short = frame(X3, false);
    short.scratch = vec![0; ROWS * X3.stride - 1].into();
    assert!(Feed::new(short, false, true, false).is_none());
    for flags in 0..16 {
        let (invert, wire, pixel, preview) = (
            flags & 1 != 0,
            flags & 2 != 0,
            flags & 4 != 0,
            flags & 8 != 0,
        );
        unsafe { start(invert, wire, pixel, preview, 2) };
        let mut f = Feed::new(frame(X3, invert), wire, pixel, preview).unwrap();
        assert!(f.install(7, 7, wire, || Some(7), || panic!()));
        for (y, n, wrong) in [
            (480, 47, false),
            (0, 80, false),
            (480, 48, true),
            (480, 49, false),
        ] {
            compare(&mut f, y, n, wrong, false);
        }
        compare(&mut f, 480, 48, false, true);
        assert_eq!(f.frame.plans.list.reads, 1 + usize::from(preview));
        for (y, n, wrong) in [
            (400, 80, true),
            (0, 0, false),
            (0, 81, false),
            (528, 1, false),
        ] {
            compare(&mut f, y, n, wrong, false);
        }
        // A gap, a duplicate, an unaligned read and a full second plane.
        for (y, n) in [(320, 80), (480, 48), (9, 1)]
            .into_iter()
            .chain(REVERSE[1..].iter().copied())
            .chain(REVERSE)
        {
            compare(&mut f, y, n, false, true);
        }
        assert_eq!(f.completed, 528);
        let expected = f.value;
        for h in [expected ^ 1, expected] {
            assert_eq!(unsafe { verify(h) }, h == expected);
            assert_eq!(f.frame.check(h, pixel, None), h == expected);
        }
        if preview {
            assert!(unsafe { freeze().is_null() });
            assert!(f.detach().is_none());
            continue;
        }
        let mut frame = f.detach().unwrap();
        let mut frozen = unsafe { Loan::take(freeze()).unwrap() };
        assert_eq!(frozen.plan_bytes(), frame.plans.charge());
        assert!(frozen.all_prepared() && frame.prepared() && !frozen.release_pixels());
        for (y, n) in [(7, 5), (7, 5), (480, 48), (0, 80)] {
            frame.scratch.fill(0xa5);
            unsafe {
                let scratch = frozen.scratch();
                scratch.write_bytes(0x5a, ROWS * 99);
                let bytes = frozen.band(y, n);
                assert_eq!(bytes, scratch);
                assert!(
                    frame.band(y as usize, n as usize).unwrap()
                        == std::slice::from_raw_parts(bytes, n as usize * 99)
                );
            }
        }
    }
}

#[test]
fn partial_digest() {
    unsafe { start(false, true, true, false, 2) };
    let mut f = Feed::new(frame(X3, false), true, true, false).unwrap();
    assert!(f.install(1, 1, true, || Some(1), || panic!()));
    // Both partial reads end with a tail shorter than a digest word.
    for (y, n) in [(480, 48), (479, 1), (400, 79)] {
        compare(&mut f, y, n, false, true);
    }
    assert_eq!(f.completed, 128);
    let plans = &f.frame.plans;
    let value = plans.popups[1].signature(plans.popups[0].signature(123));
    assert_eq!(plans.signature(false, Some(123)), Some(value));
    assert!(unsafe { Loan::take(freeze()) }.is_some());
}

#[test]
fn nested_loan() {
    unsafe { start(false, false, false, false, 0) };
    let mut nested = frame(X3, true);
    nested.plans.underlay = Some(unsafe { Underlay::new(Loan::take(freeze()).unwrap(), X3) });
    let [first, last] = *Box::<[Layer; 2]>::try_from(nested.plans.popups)
        .ok()
        .unwrap();
    nested.plans.list = first;
    nested.plans.popups = Box::new([last]);
    assert!(nested.prepared() && nested.plans.signature(false, None).is_none());
    assert_eq!(nested.plans.charge(), 96 + 8 + 2 * size_of::<usize>());
    let mut full = frame(X3, true);
    for (y, n) in REVERSE {
        assert!(nested.band(y, n).unwrap() == full.band(y, n).unwrap());
    }
}

#[test]
fn x4_and_failures() {
    for forward in [true, false] {
        let panel = Panel {
            forward,
            height: 480,
            stride: 100,
        };
        let mut f = Feed::new(frame(panel, false), true, false, false).unwrap();
        assert!(!f.install(7, 8, true, || panic!(), || panic!()));
        assert!(!f.install(7, 7, false, || panic!(), || panic!()));
        assert!(!f.install(7, 7, true, || None, || panic!()));
        let mut detached = false;
        assert!(!f.install(7, 7, true, || Some(8), || detached = true));
        assert!(detached);
        assert!(f.install(7, 7, true, || Some(7), || panic!()));
        let mut rows = Rows::new(100);
        for i in 0..6 {
            let y = if forward { i * 80 } else { 400 - i * 80 };
            let bytes = f.paint(y, 80).unwrap();
            assert!(bytes
                .iter()
                .zip(rows.paint(y, 80).unwrap())
                .all(|(b, r)| *b == !(r.wrapping_add(37) ^ 91)));
            assert_eq!(f.completed, usize::from(i + 1) * 80);
        }
        f.frame.plans.list.source.as_mut().unwrap().fail_at = Some(80);
        assert!(f.paint(80, 80).is_err());
        assert_eq!(f.calls, 6);
        let mut frame = f.detach().unwrap();
        assert!(frame.band(0, 81).is_none());
        frame.scratch = vec![0; 7999].into();
        assert!(Feed::new(frame, false, false, false).is_none());
    }
}
