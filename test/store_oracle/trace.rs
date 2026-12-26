#![forbid(unsafe_code)]
extern crate alloc;
use crate::settings::wire::ordered_vector;
use alloc::{collections::TryReserveError, vec::Vec};

pub trait Measure {
    fn ordered_reserve(&mut self, n: usize) -> Result<(), TryReserveError>;
}
impl<T> Measure for Vec<T> {
    fn ordered_reserve(&mut self, n: usize) -> Result<(), TryReserveError> {
        let width = core::mem::size_of::<T>();
        ordered_vector(0, n, self.len(), self.capacity(), width);
        let result = self.try_reserve_exact(n);
        ordered_vector(
            1 + usize::from(result.is_err()),
            n,
            self.len(),
            self.capacity(),
            width,
        );
        result
    }
}
