// SAFETY(unsafe_code): The host replay keeps the aligned plan buffer and borrowed bitmap slices live through each synchronous callback.
use crate::placement::{Bitmap, PaintKind, Position};
use std::cell::Cell;
mod abi {
    pub struct Resources;
    pub const MEMORY_DEFAULT: usize = 0;
}
// Same aligned allocation extent as the packed plan, without the device service.
struct Buffer(Box<[std::cell::UnsafeCell<u64>]>);
impl Buffer {
    fn allocate(_: &abi::Resources, _: usize, n: usize) -> Option<Self> {
        Some(Self(
            (0..n.div_ceil(8))
                .map(|_| std::cell::UnsafeCell::new(0))
                .collect(),
        ))
    }
    fn as_ptr(&self) -> *mut u8 {
        self.0.as_ptr().cast_mut().cast()
    }
}

pub fn counts(pictures: &[Bitmap]) -> (usize, usize, usize, usize) {
    let mut plan = GrayPlan::new(&abi::Resources).unwrap();
    plan.index_mut().records = Records::Packed;
    plan.index_mut().valid.set(true);
    for &bitmap in pictures {
        // SAFETY: the fixture holds each face until the plan is dropped.
        unsafe {
            plan.add_packed(0, 0, bitmap);
        }
    }
    assert!(plan.valid());
    let index = plan.index();
    (
        index.count,
        index.descriptors,
        index.count * size_of::<Position>() + index.descriptors * size_of::<Bitmap>(),
        PLAN_BYTES,
    )
}
