//! The recorded QR code when its bitmap is refused or its text cannot be encoded.
#![allow(dead_code)]
use std::cell::{Cell, RefCell};

thread_local! {
    static REFUSE: Cell<bool> = const { Cell::new(false) };
    static LIVE: Cell<usize> = const { Cell::new(0) };
    static ENCODES: Cell<bool> = const { Cell::new(true) };
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
fn event(text: String) {
    EVENTS.with_borrow_mut(|all| all.push(text));
}
mod xp_core {
    pub mod glyph {
        pub struct Clip { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
    }
    pub mod assets {
        pub fn qr_bitmap_plan(text: &[u8]) -> (&[u8], u8, usize) {
            (text, 4, 137)
        }
        pub fn qr_origin(size: i32, bounds: [i32; 4]) -> Option<(i32, i32, i32)> {
            assert_eq!((size, bounds), (33, [5, 9, 99, 99]));
            Some((5, 9, 3))
        }
    }
}
mod xp_ui {
    pub mod scene {
        #[derive(Clone, Copy)]
        pub struct Rect { pub x: i16, pub y: i16, pub w: i16, pub h: i16 }
    }
}
mod ui_plan {
    use super::{xp_core::glyph::Clip, xp_ui::scene::Rect};
    pub struct Plan(pub bool);
    pub struct Image {
        pub bits: *const u8, pub rect: Rect, pub width: u16, pub height: u16, pub mode: u8, pub rotation: u8,
        pub flags: u8,
    }
    pub unsafe fn xp_ui_plan_image(_: &mut Plan, i: &Image, clip: Clip, orientation: u8, _: bool) {
        assert_eq!((*i.bits, *i.bits.add(136)), (0xa5, 0xa5), "the bitmap ended before the plan read it");
        assert_eq!((clip.left, clip.top, clip.right, clip.bottom), (0, 2, 480, 802));
        super::event(format!("image {},{} {}x{} of {} turn{orientation}", i.rect.x, i.rect.y, i.rect.w, i.rect.h, i.width));
    }
    pub unsafe fn xp_ui_plan_ready(plan: &Plan) -> bool {
        plan.0
    }
}
mod app {
    pub mod abi {
        pub const MEMORY_DEFAULT: u8 = 0;
        pub struct Resources;
        #[repr(C)]
        pub struct Text(pub *const u8, pub usize);
        impl Text {
            pub fn from_bytes(bytes: &[u8]) -> Self {
                Self(bytes.as_ptr(), bytes.len())
            }
        }
    }
    pub mod resources {
        use crate::{LIVE, REFUSE};
        pub struct Buffer(pub(super) Vec<u8>);
        impl Buffer {
            pub unsafe fn allocate(_: &'static super::abi::Resources, _: u8, bytes: usize) -> Option<Self> {
                (!REFUSE.get()).then(|| {
                    LIVE.set(LIVE.get() + 1);
                    Self(vec![0; bytes])
                })
            }
            pub fn as_ptr(&self) -> *mut u8 {
                self.0.as_ptr().cast_mut()
            }
        }
        impl Drop for Buffer {
            fn drop(&mut self) {
                self.0.fill(0);
                LIVE.set(LIVE.get() - 1);
            }
        }
    }
    pub mod scene {
        pub mod list {
            pub struct Glyphs { pub orientation: u8 }
            pub struct Target { pub glyphs: Glyphs }
            pub unsafe fn target() -> Target {
                Target { glyphs: Glyphs { orientation: 2 } }
            }
        }
    }
    pub mod qr {
        use super::{abi, resources::Buffer};

        pub fn fill(
            _: &abi::Resources,
            text: &[u8],
            version: u8,
            bits: Option<&mut Buffer>,
            bytes: usize,
        ) -> bool {
            assert_eq!((text, version, bytes), (&b"Rust"[..], 4, 137));
            crate::event("encode".into());
            let bitmap = &mut bits.expect("missing bitmap").0;
            assert_eq!(bitmap.len(), bytes);
            bitmap.fill(0xa5);
            crate::ENCODES.get()
        }
    }
    pub mod qr_plan;
}
use app::{abi, qr_plan};
use xp_ui::scene::Rect;

fn main() {
    let record = |ready: bool| {
        let mut plan = ui_plan::Plan(ready);
        let (bounds, clip) = (Rect { x: 5, y: 9, w: 99, h: 99 }, Rect { x: 0, y: 2, w: 480, h: 800 });
        let plan = std::ptr::from_mut(&mut plan).cast();
        let done = unsafe { qr_plan::record(&abi::Resources, plan, bounds, clip, b"Rust") };
        assert_eq!(LIVE.get(), 0, "the bitmap stays");
        (done, EVENTS.take())
    };
    let image = "image 5,9 99x99 of 33 turn2";
    assert_eq!(record(true), (true, vec!["encode".into(), image.into()]));
    assert_eq!(record(false), (false, vec!["encode".into(), image.into()]), "a refused plan");
    ENCODES.set(false);
    assert_eq!(record(true), (false, vec!["encode".into()]), "a text without a code");
    REFUSE.set(true);
    assert_eq!(record(true), (false, vec![]), "a refused bitmap");
    println!("Recorded a QR code and refused its bitmap, its text and its plan");
}
