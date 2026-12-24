//! The shipping progress.rs over the cases of Progress.cpp, and its use of a receipt.
#![allow(dead_code)]
mod xp_core {
    pub mod glyph {
        pub struct GlyphTarget {
            pub width: i32,
            pub height: i32,
            pub orientation: u8,
        }
    }
}
mod xp_ui {
    pub mod scene {
        #[derive(Clone, Copy)]
        pub struct Rect {
            pub x: i16,
            pub y: i16,
            pub w: i16,
            pub h: i16,
        }
    }
}
mod layers {
    pub const ROWS: usize = 80;
    pub const SEED: u32 = 2166136261;
    #[derive(Clone, Copy)]
    pub struct Panel {
        pub height: usize,
        pub stride: usize,
    }
    impl Panel {
        pub fn bands(self) -> impl Iterator<Item = (usize, usize)> {
            (0..self.height / ROWS).map(|i| (i * ROWS, ROWS))
        }
    }
    pub trait Ports {
        fn panel(&self) -> Panel;
        fn strip(&self) -> *mut u8;
        fn fill(&self, first: usize) -> bool;
    }
    pub struct Frame<P: Ports> {
        pub ports: P,
    }
    impl<P: Ports> Frame<P> {
        pub unsafe fn paint(&self, _: *mut u8, first: usize, _: usize) -> bool {
            self.ports.fill(first)
        }
    }
    pub struct Receipt(pub u32);
    impl Receipt {
        pub fn set_outside(&mut self, value: u32) {
            self.0 = value;
        }
    }
}
mod progress;
use layers::{Frame, Panel, Ports, Receipt};
use progress::{unchanged, Window};
use std::cell::{Cell, RefCell};

struct Host {
    height: usize,
    strip: RefCell<Vec<u8>>,
    changed: Cell<i32>,
    painted: RefCell<Vec<usize>>,
}
impl Ports for Host {
    fn panel(&self) -> Panel {
        Panel { height: self.height, stride: 100 }
    }
    fn strip(&self) -> *mut u8 {
        self.strip.borrow_mut().as_mut_ptr()
    }
    fn fill(&self, first: usize) -> bool {
        let changed = self.changed.get();
        self.painted.borrow_mut().push(first);
        if changed == -2 && first == 160 || changed == -3 {
            return false;
        }
        for (i, byte) in self.strip.borrow_mut().iter_mut().enumerate() {
            let at = (first * 100 + i) as i32;
            *byte = (at * 7 + i32::from(at == changed)) as u8;
        }
        true
    }
}
const RECTS: [[i16; 4]; 12] = [
    [0, 700, 480, 60], [8, 100, 16, 2], [3, 5, 9, 11], [0, 0, 480, 800],
    [0, 0, 1, 1], [-5, -7, 20, 20], [470, 790, 40, 40], [900, 900, 5, 5],
    [10, 10, 0, 5], [10, 10, 5, -1], [1, 79, 7, 82], [0, 720, 480, 80],
];
fn main() {
    for height in [480, 528] {
        for orientation in 0..4 {
            for [x, y, w, h] in RECTS {
                let target = xp_core::glyph::GlyphTarget { width: 800, height, orientation };
                let window = Window::of(&target, xp_ui::scene::Rect { x, y, w, h });
                print!("{window:?}");
                let mut frame = Frame {
                    ports: Host {
                        height: height as usize,
                        strip: RefCell::new(vec![0; 8000]),
                        changed: Cell::new(0),
                        painted: RefCell::default(),
                    },
                };
                for changed in [-1, 0, 99, 1450, 30000, 30062, 30099, 47999, -2] {
                    frame.ports.changed.set(changed);
                    print!(" {}", describe(&mut frame, window));
                }
                println!();
            }
        }
    }
}
/// The digest, after the rules for `previous` and a refused first strip.
fn describe(frame: &mut Frame<Host>, window: Option<Window>) -> u32 {
    let changed = frame.ports.changed.get();
    let mut shown = Receipt(7);
    frame.ports.painted.borrow_mut().clear();
    let run = |receipt: &mut Receipt, previous| {
        let mut abandoned = false;
        let same = unsafe { unchanged(frame, receipt, window, previous, || abandoned = true) };
        (same, abandoned)
    };
    let quiet = changed == -1;
    let first = run(&mut shown, 0);
    assert!(!first.0 && !first.1, "a first picture has no window");
    if quiet {
        let mut painted = frame.ports.painted.borrow_mut();
        // An unknown digest paints the first band once more. The panel reads it first.
        if shown.0 == 0 {
            assert_eq!(painted.pop(), Some(0));
        }
        for first in painted.iter() {
            print!(" {first}");
        }
    } else {
        let mut next = Receipt(7);
        assert_eq!(run(&mut next, shown.0), (shown.0 != 0, false));
        assert_eq!(next.0, shown.0);
        assert!(!run(&mut next, shown.0 ^ 1).0);
        frame.ports.changed.set(-3);
        let refused = unsafe {
            let mut abandoned = false;
            let same = unchanged(frame, &mut next, window, shown.0, || abandoned = true);
            (same, abandoned, next.0)
        };
        assert_eq!(refused, (false, true, 0));
        frame.ports.changed.set(changed);
    }
    shown.0
}
