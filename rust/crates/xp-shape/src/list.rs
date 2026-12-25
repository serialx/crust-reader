//! The growable array of the shaper: room is reserved first, which can fail, and nothing
//! grows past the reservation.

use alloc::vec::Vec;
use core::{
    ops::{Deref, DerefMut},
    ptr,
};

#[derive(Debug)]
pub struct List<T>(Vec<T>);

impl<T> Default for List<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Deref for List<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<T> DerefMut for List<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.0
    }
}

impl<T> List<T> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }
}

impl<T: Copy> List<T> {
    pub fn capacity(&self) -> usize {
        self.0.capacity()
    }

    /// Room for `count` elements in all. False when the memory is not there.
    #[must_use]
    pub fn reserve(&mut self, count: usize) -> bool {
        self.0
            .try_reserve_exact(count.saturating_sub(self.0.len()))
            .is_ok()
    }

    /// Appends within the reservation. False, without a change, when it is full.
    pub fn push(&mut self, value: T) -> bool {
        self.extend(&[value])
    }

    /// Appends all of `values` within the reservation, or none of them.
    pub fn extend(&mut self, values: &[T]) -> bool {
        let len = self.0.len();
        if self.0.capacity() - len < values.len() {
            return false;
        }
        // SAFETY: the values fit the spare capacity, which no reference can overlap.
        unsafe {
            ptr::copy_nonoverlapping(values.as_ptr(), self.0.as_mut_ptr().add(len), values.len());
            self.0.set_len(len + values.len());
        }
        true
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Drops the elements from `count` on. A longer `count` changes nothing.
    pub fn truncate(&mut self, count: usize) {
        if count < self.0.len() {
            // SAFETY: the first `count` elements are initialised, and T has no destructor.
            unsafe { self.0.set_len(count) }
        }
    }

    /// Moves element `from` to position `to` and shifts what lies between.
    pub fn relocate(&mut self, from: usize, to: usize) {
        if from >= self.0.len() || to >= self.0.len() {
            return;
        }
        // SAFETY: both positions, and so all between them, are inside the list.
        unsafe {
            let first = self.0.as_mut_ptr();
            let moved = *first.add(from);
            if from < to {
                ptr::copy(first.add(from + 1), first.add(from), to - from);
            } else {
                ptr::copy(first.add(to), first.add(to + 1), from - to);
            }
            *first.add(to) = moved;
        }
    }

    /// Deletes element `i`. A position past the end changes nothing.
    pub fn remove(&mut self, i: usize) {
        if let Some(last) = self.0.len().checked_sub(1).filter(|&last| i <= last) {
            self.relocate(i, last);
            self.truncate(last);
        }
    }

    /// Writes element `i`. A position past the end changes nothing.
    pub fn set(&mut self, i: usize, value: T) {
        if let Some(element) = self.0.get_mut(i) {
            *element = value;
        }
    }
}

impl<T: Copy + Default> List<T> {
    /// Element `i`, or the default value past the end.
    pub fn at(&self, i: usize) -> T {
        self.0.get(i).copied().unwrap_or_default()
    }
}
