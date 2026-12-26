#![allow(unsafe_code)]
//! Budgeted memory for tables, faces and shaped runs.

use crate::host::{Event, Host};
use core::{marker::PhantomData, mem::size_of, ptr};

/// Each block starts with its size, so that freeing it keeps the total exact.
const HEADER: usize = size_of::<usize>();

/// Counters of the service, for tests and diagnostics.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    pub current: usize,
    pub peak: usize,
    /// Allocations refused.
    pub failures: u32,
    /// Runs that were shaped, and runs served from the cache or the memo.
    pub shaped_runs: u32,
    pub reused_runs: u32,
}

pub struct Memory<H: Host> {
    pub budget: usize,
    current: usize,
    peak: usize,
    pub failures: u32,
    /// Sources that could not be read now.
    pub unavailable: u32,
    /// Heap of the plans, which do not count against the budget.
    pub plans: usize,
    _host: PhantomData<fn() -> H>,
}

impl<H: Host> Memory<H> {
    pub const fn new() -> Self {
        Self {
            budget: H::LIMITS.budget,
            current: 0,
            peak: 0,
            failures: 0,
            unavailable: 0,
            plans: 0,
            _host: PhantomData,
        }
    }

    pub fn current(&self) -> usize {
        self.current
    }
    pub fn stats(&self) -> Stats {
        Stats {
            current: self.current.wrapping_add(self.plans),
            peak: self.peak.wrapping_add(self.plans),
            failures: self.failures,
            ..Stats::default()
        }
    }

    /// Loads that failed for a reason that may pass.
    pub fn transient_failures(&self) -> u32 {
        self.failures.wrapping_add(self.unavailable)
    }

    /// The largest layout font that a source may read into the heap.
    pub fn heap_source(&self) -> usize {
        self.budget.min(H::LIMITS.heap_source)
    }

    fn admits(&self, bytes: usize) -> bool {
        let block = bytes.saturating_add(HEADER);
        self.current.saturating_add(bytes) <= self.budget
            && (H::LIMITS.reserve == 0
                || (H::free_heap() >= block.saturating_add(H::LIMITS.reserve)
                    && H::largest_block() >= block))
    }

    /// Null when the budget or the heap refuses.
    pub fn allocate(&mut self, bytes: usize) -> *mut u8 {
        if self.admits(bytes) {
            let base = H::allocate(bytes + HEADER); // `admits` bounds it by the budget
            if !base.is_null() {
                self.current += bytes;
                self.peak = self.peak.max(self.current);
                // SAFETY: the block starts with room for the header.
                return unsafe {
                    base.cast::<usize>().write(bytes);
                    base.add(HEADER)
                };
            }
        }
        self.refuse(bytes);
        ptr::null_mut()
    }

    #[cold]
    fn refuse(&mut self, bytes: usize) {
        if self.failures & 0x3F == 0 {
            H::log(Event::Refused {
                bytes,
                in_use: self.current,
                budget: self.budget,
                free: H::free_heap(),
                largest: H::largest_block(),
            });
        }
        self.failures = self.failures.wrapping_add(1);
    }

    /// # Safety
    /// `block` is null, or came from `allocate` and is not used afterwards.
    pub unsafe fn free(&mut self, block: *mut u8) {
        if !block.is_null() {
            let base = block.sub(HEADER);
            self.current = self.current.wrapping_sub(base.cast::<usize>().read());
            H::free(base);
        }
    }

    pub fn note_plan(&mut self, bytes: usize) {
        self.plans = self.plans.wrapping_add(bytes);
    }
    pub fn drop_plan(&mut self, bytes: usize) {
        self.plans = self.plans.wrapping_sub(bytes);
    }
}

impl<H: Host> Default for Memory<H> {
    fn default() -> Self {
        Self::new()
    }
}
