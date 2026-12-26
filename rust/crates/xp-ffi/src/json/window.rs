#![forbid(unsafe_code)]
//! One optional SD sector, shared by the two passes and any interleaved
//! string comparisons. A failed allocation leaves direct reads available.
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::vec::Vec;

const SECTOR: usize = 512;

#[derive(Default)]
pub(crate) struct Window {
    bytes: Vec<u8>,
    start: usize,
    end: usize,
}

impl Window {
    pub(crate) fn new() -> Self {
        let mut window = Self::default();
        if window.bytes.try_reserve_exact(SECTOR).is_ok() {
            window.bytes.resize(SECTOR, 0);
        }
        window
    }

    pub(crate) fn read(
        &mut self,
        size: usize,
        offset: usize,
        out: &mut [u8],
        mut fetch: impl FnMut(usize, &mut [u8]) -> bool,
    ) -> bool {
        let Some(remaining) = size.checked_sub(offset) else {
            return false;
        };
        if out.len() > remaining {
            return false;
        }
        if self.bytes.is_empty() || out.len() > SECTOR {
            return fetch(offset, out);
        }
        if offset < self.start || offset + out.len() > self.end {
            self.end = 0;
            let count = SECTOR.min(remaining);
            let Some(buf) = self.bytes.get_mut(..count) else {
                return false;
            };
            if !fetch(offset, buf) {
                return false;
            }
            self.start = offset;
            self.end = offset + count;
        }
        let at = offset - self.start;
        let Some(bytes) = self.bytes.get(at..at + out.len()) else {
            return false;
        };
        out.copy_from_slice(bytes);
        true
    }
}
