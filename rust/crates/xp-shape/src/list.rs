#![allow(unsafe_code)]
//! The growable array of the shaper: room is reserved first, which can fail, and nothing
//! grows past the reservation.

use alloc::alloc::{alloc, dealloc, realloc};
use core::{
    alloc::Layout,
    marker::PhantomData,
    mem,
    ops::{Deref, DerefMut},
    ptr::{self, NonNull},
    slice,
};

/// It allocates by itself. A `Vec` would share its growing code with the rest of the firmware,
/// which is compiled for less stack than this crate.
#[derive(Debug)]
pub struct List<T> {
    data: NonNull<T>,
    len: usize,
    capacity: usize,
    owned: PhantomData<T>,
}

// SAFETY: the list owns its elements, as a `Vec` does.
unsafe impl<T: Send> Send for List<T> {}
unsafe impl<T: Sync> Sync for List<T> {}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Deref for List<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        // SAFETY: the first `len` elements are initialised.
        unsafe { slice::from_raw_parts(self.data.as_ptr(), self.len) }
    }
}

impl<T> DerefMut for List<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: the first `len` elements are initialised.
        unsafe { slice::from_raw_parts_mut(self.data.as_ptr(), self.len) }
    }
}

impl<T> List<T> {
    pub const fn new() -> Self {
        const { assert!(mem::size_of::<T>() != 0 && !mem::needs_drop::<T>()) };
        Self {
            data: NonNull::dangling(),
            len: 0,
            capacity: 0,
            owned: PhantomData,
        }
    }

    fn layout(count: usize) -> Option<Layout> {
        Layout::array::<T>(count).ok()
    }
}

impl<T> Drop for List<T> {
    fn drop(&mut self) {
        if let Some(layout) = Self::layout(self.capacity).filter(|_| self.capacity != 0) {
            // SAFETY: `reserve` made the block with this layout.
            unsafe { dealloc(self.data.as_ptr().cast(), layout) };
        }
    }
}

impl<T: Copy> List<T> {
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Room for `count` elements in all. False when the memory is not there.
    #[must_use]
    pub fn reserve(&mut self, count: usize) -> bool {
        if count <= self.capacity {
            return true;
        }
        let (Some(old), Some(new)) = (Self::layout(self.capacity), Self::layout(count)) else {
            return false;
        };
        // SAFETY: the new size is not zero, and a block that exists has the layout `old`.
        let block = unsafe {
            if self.capacity == 0 {
                alloc(new)
            } else {
                realloc(self.data.as_ptr().cast(), old, new.size())
            }
        };
        let Some(data) = NonNull::new(block.cast()) else {
            return false;
        };
        self.data = data;
        self.capacity = count;
        true
    }

    /// Appends within the reservation. False, without a change, when it is full.
    pub fn push(&mut self, value: T) -> bool {
        self.extend(&[value])
    }

    /// Appends all of `values` within the reservation, or none of them.
    pub fn extend(&mut self, values: &[T]) -> bool {
        if self.capacity - self.len < values.len() {
            return false;
        }
        // SAFETY: the values fit the spare capacity, which no reference can overlap.
        unsafe {
            let end = self.data.as_ptr().add(self.len);
            ptr::copy_nonoverlapping(values.as_ptr(), end, values.len());
        }
        self.len += values.len();
        true
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Drops the elements from `count` on. A longer `count` changes nothing.
    pub fn truncate(&mut self, count: usize) {
        self.len = self.len.min(count);
    }

    /// Moves element `from` to position `to` and shifts what lies between.
    pub fn relocate(&mut self, from: usize, to: usize) {
        if from >= self.len || to >= self.len {
            return;
        }
        // SAFETY: both positions, and so all between them, are inside the list.
        unsafe {
            let first = self.data.as_ptr();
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
        if let Some(last) = self.len.checked_sub(1).filter(|&last| i <= last) {
            self.relocate(i, last);
            self.truncate(last);
        }
    }

    /// Writes element `i`. A position past the end changes nothing.
    pub fn set(&mut self, i: usize, value: T) {
        if let Some(element) = self.get_mut(i) {
            *element = value;
        }
    }
}

impl<T: Copy + Default> List<T> {
    /// Element `i`, or the default value past the end.
    pub fn at(&self, i: usize) -> T {
        self.get(i).copied().unwrap_or_default()
    }
}
