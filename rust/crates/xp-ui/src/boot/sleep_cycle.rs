#![forbid(unsafe_code)]
//! The two persisted words of one SleepImageCycle. Standard and overlay
//! selections advance independently. Random draws use Arduino's exclusive bound.
use core::num::NonZeroU16;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Cycle {
    pub count: u32,
    pub state: u32,
}

const LOOKBACK: usize = 5;
const SEED_ATTEMPTS: usize = 16;

struct Permutation {
    total: u32,
    modulus: u32,
}

impl Permutation {
    fn step(&self, index: u32, seed: u32) -> u32 {
        (5 * index + 2 * seed + 1) & (self.modulus - 1)
    }

    // Invert the completed permutation, skipping states outside the directory.
    fn recent(&self, mut index: u32, seed: u32, out: &mut [u16]) {
        const INVERSE: u32 = 0xcccc_cccd;
        for slot in out {
            *slot = index as u16;
            loop {
                index = index.wrapping_sub(2 * seed + 1).wrapping_mul(INVERSE) & (self.modulus - 1);
                if index < self.total {
                    break;
                }
            }
        }
    }

    fn start(
        &self,
        previous: &[u16],
        old_seed: u32,
        random: &mut impl FnMut(u32) -> u32,
    ) -> (u32, u32) {
        let mut best = (old_seed, 0);
        let mut score = LOOKBACK + 1;
        for _ in 0..SEED_ATTEMPTS {
            let seed = random(self.modulus);
            let mut first = seed;
            // Odd increment and multiplier 5 give a full period for 2^k.
            // At most half of the directory is excluded by the lookback.
            loop {
                first = self.step(first, seed);
                if first < self.total && !previous.contains(&(first as u16)) {
                    break;
                }
            }
            let overlap = if !previous.is_empty() && seed == old_seed {
                (previous.len() / 2).max(1)
            } else {
                let mut index = first;
                let mut matches = 0;
                for _ in 1..previous.len() {
                    index = self.advance(index, seed);
                    matches += usize::from(previous.contains(&(index as u16)));
                }
                matches
            };
            if overlap < score {
                score = overlap;
                best = (seed, first);
            }
            if overlap == 0 {
                break;
            }
        }
        best
    }

    fn advance(&self, mut index: u32, seed: u32) -> u32 {
        loop {
            index = self.step(index, seed);
            if index < self.total {
                return index;
            }
        }
    }
}

impl Cycle {
    /// A zero remainder in the middle of validation continues the same
    /// permutation. Only the next sleep normally chooses a new seed.
    pub(super) fn wrap(&mut self) -> bool {
        if self.count >> 16 != 0 {
            return false;
        }
        self.count |= self.count << 16;
        true
    }

    pub(super) fn restart(&mut self, change_seed: bool, random: &mut impl FnMut(u32) -> u32) {
        let total = self.count & 0xffff;
        self.count = ((total - 1) << 16) | total;
        if change_seed && total > 2 {
            let modulus = total.next_power_of_two();
            let seed = ((self.state >> 16) + 1 + random(modulus / 2 - 1)) % modulus;
            self.state = (seed << 16) | (self.state & 0xffff);
        }
    }

    #[inline(never)]
    pub fn next(&mut self, files: NonZeroU16, random: &mut impl FnMut(u32) -> u32) -> u16 {
        let files = files.get();
        let total = u32::from(files);
        let order = Permutation {
            total,
            modulus: total.next_power_of_two(),
        };
        let mut left = self.count >> 16;
        let same = self.count as u16 == files;
        let mut seed = self.state >> 16;
        let mut index = self.state & 0xffff;
        if left == 0 || !same || left > total || index >= order.modulus {
            let mut recent = [0; LOOKBACK];
            let window = if left == 0 && same && index < total {
                (total as usize / 2).min(LOOKBACK)
            } else {
                0
            };
            order.recent(index, seed, &mut recent[..window]);
            (seed, index) = order.start(&recent[..window], seed, random);
            left = total;
        } else {
            index = order.advance(index, seed);
        }
        self.count = ((left - 1) << 16) | total;
        self.state = (seed << 16) | index;
        index as u16
    }
}
