//! Host replay after admission. Plans own the resources needed for every read.
use super::loans::Loan;
use xp_display::{constants::INVALID, frame::Source};

pub const ROWS: usize = 80;

#[derive(Clone, Copy)]
pub struct Panel {
    pub height: usize,
    pub stride: usize,
    pub forward: bool,
}

impl Panel {
    pub fn bands(self) -> impl Iterator<Item = (usize, usize)> {
        let count = self.height.div_ceil(ROWS);
        (0..count).map(move |i| {
            let y = if self.forward { i } else { count - i - 1 } * ROWS;
            (y, ROWS.min(self.height - y))
        })
    }
}

pub trait Plan {
    fn replay(&mut self, first: usize, pixels: &mut [u8]) -> bool;
    fn signature(&self, seed: u32) -> u32;
    fn bytes(&self) -> usize;
}

pub struct Underlay {
    loan: Loan,
    panel: Panel,
}

impl Underlay {
    /// Safety: the prepared loan must serve every successful read with at
    /// least rows * panel.stride bytes independent of the consumer's strip.
    pub unsafe fn new(loan: Loan, panel: Panel) -> Self {
        Self { loan, panel }
    }
}

pub struct Plans<P> {
    pub list: P,
    pub popups: Box<[P]>,
    pub invert: bool,
    pub underlay: Option<Underlay>,
}

impl<P: Plan> Plans<P> {
    // A verified list can supply its saved signature under a new popup.
    pub fn signature(&self, uc8279d: bool, verified_list: Option<u32>) -> Option<u32> {
        if uc8279d || self.underlay.is_some() {
            return None;
        }
        let base = verified_list
            .filter(|_| !self.popups.is_empty())
            .unwrap_or_else(|| self.list.signature(2166136261 ^ u32::from(self.invert)));
        Some(self.popups.iter().fold(base, |s, p| p.signature(s)))
    }

    // Native slot array with all entries occupied, including header and cookie.
    pub fn charge(&self) -> usize {
        let slots = if self.popups.is_empty() {
            0
        } else {
            8 + (1 + self.popups.len()) * size_of::<usize>()
        };
        self.underlay.as_ref().map_or(0, |u| u.loan.plan_bytes())
            + self.list.bytes()
            + slots
            + self.popups.iter().map(Plan::bytes).sum::<usize>()
    }

    pub fn paint(&mut self, panel: Panel, dst: &mut [u8], first: usize, rows: usize) -> bool {
        if rows == 0
            || rows > panel.height
            || first > panel.height - rows
            || dst.len() < rows * panel.stride
        {
            return false;
        }
        let dst = &mut dst[..rows * panel.stride];
        if let Some(parent) = &mut self.underlay {
            if rows > ROWS
                || panel.height != parent.panel.height
                || panel.stride != parent.panel.stride
            {
                return false;
            }
            // Prepared native loan of this panel, independent of our scratch.
            // Consume its pixels before the next read or release.
            unsafe {
                let src = parent.loan.band(first as i32, rows as i32);
                if src.is_null() {
                    return false;
                }
                std::ptr::copy_nonoverlapping(src, dst.as_mut_ptr(), dst.len());
            }
        }
        for plan in std::iter::once(&mut self.list).chain(&mut self.popups) {
            if !plan.replay(first, dst) {
                return false;
            }
        }
        invert(dst, self.invert);
        true
    }
}

fn invert(bytes: &mut [u8], enabled: bool) {
    if enabled {
        for b in bytes {
            *b = !*b;
        }
    }
}

pub fn digest(mut value: u32, pixels: &[u8]) -> u32 {
    let mut step = |word: u32| value = (value.rotate_left(5) ^ word).wrapping_mul(0x9e3779b1);
    let (words, tail) = pixels.as_chunks::<4>();
    for word in words {
        step(u32::from_le_bytes(*word));
    }
    for &byte in tail {
        step(u32::from(byte));
    }
    value
}

// Moving the frame transfers both the plan stack and its one strip.
pub struct Frozen<P> {
    pub plans: Plans<P>,
    pub panel: Panel,
    pub scratch: Box<[u8]>,
}

impl<P: Plan> Frozen<P> {
    pub fn prepared(&self) -> bool {
        self.plans
            .underlay
            .as_ref()
            .is_none_or(|u| u.loan.all_prepared())
    }

    pub fn band(&mut self, first: usize, rows: usize) -> Option<&[u8]> {
        if rows > ROWS || !self.plans.paint(self.panel, &mut self.scratch, first, rows) {
            return None;
        }
        Some(&self.scratch[..rows * self.panel.stride])
    }

    pub fn check(&mut self, expected: u32, uc8279d: bool, verified_list: Option<u32>) -> bool {
        if let Some(signature) = self.plans.signature(uc8279d, verified_list) {
            return signature == expected;
        }
        self.panel
            .bands()
            .try_fold(0, |h, (y, n)| Some(digest(h, self.band(y, n)?)))
            == Some(expected)
    }

    pub fn prime(&mut self) -> bool {
        let Some((y, n)) = self.panel.bands().next() else {
            return false;
        };
        self.scratch.len() >= ROWS * self.panel.stride && self.band(y, n).is_some()
    }
}

pub struct Feed<P> {
    pub frame: Frozen<P>,
    pub wire_inverted: bool,
    pub preview: bool,
    pub uc8279d: bool,
    pub calls: usize,
    pub completed: usize,
    pub value: u32,
    pub operations: bool,
}

impl<P: Plan> Feed<P> {
    pub fn new(
        mut frame: Frozen<P>,
        wire_inverted: bool,
        uc8279d: bool,
        preview: bool,
    ) -> Option<Self> {
        if !frame.prime() {
            return None;
        }
        Some(Self {
            frame,
            wire_inverted,
            uc8279d,
            preview,
            calls: 0,
            completed: 0,
            value: 0,
            operations: false,
        })
    }

    pub fn detach(self) -> Option<Frozen<P>> {
        (!self.preview).then_some(self.frame)
    }

    // A generation change after install requires detaching.
    pub fn install(
        &mut self,
        generation: u32,
        current: u32,
        inverted: bool,
        install: impl FnOnce() -> Option<u32>,
        detach: impl FnOnce(),
    ) -> bool {
        if generation != current || inverted != self.wire_inverted {
            return false;
        }
        let Some(after) = install() else { return false };
        if after != generation {
            detach();
            return false;
        }
        if !self.preview {
            self.record_signature();
        }
        true
    }

    fn record_signature(&mut self) {
        let signature = self.frame.plans.signature(self.uc8279d, None);
        self.operations = signature.is_some();
        if let Some(value) = signature {
            self.value = value;
        }
    }

    pub fn read(&mut self, dest: *const u8, y: usize, n: usize) -> Result<&[u8], u32> {
        let panel = self.frame.panel;
        let first = self.calls == 0;
        if first && self.preview {
            self.record_signature();
        }
        if dest != self.frame.scratch.as_ptr()
            || !(1..=ROWS).contains(&n)
            || n > panel.height
            || y > panel.height - n
            || (first && Some((y, n)) != panel.bands().next())
            || ((!first || self.preview) && self.frame.band(y, n).is_none())
        {
            return Err(INVALID);
        }
        let bytes = &mut self.frame.scratch[..n * panel.stride];
        let offset = if panel.forward {
            y
        } else {
            panel.height - y - n
        };
        if offset == self.completed {
            if !self.operations {
                self.value = digest(self.value, bytes);
            }
            self.completed += n;
        }
        invert(bytes, self.wire_inverted);
        self.calls += 1;
        Ok(bytes)
    }
}

impl<P: Plan> Source for Feed<P> {
    fn rows(&self) -> u16 {
        ROWS as u16
    }
    fn paint(&mut self, y: u16, n: u16) -> Result<&[u8], u32> {
        self.read(self.frame.scratch.as_ptr(), y.into(), n.into())
    }
}
