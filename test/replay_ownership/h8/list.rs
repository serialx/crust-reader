//! A replay owns its short-lived plans. Only completed updates change the receipt.
use super::{bands::*, options::option_slot, Draw, Host};
use collector::slot_bytes;

pub type Rect = [i32; 4];

#[repr(u8)]
pub enum Screen {
    Underlay = 1,
    List = 2,
    Popup = 5,
    Toolbar = 6,
}

#[derive(Clone, Copy)]
pub enum Entry {
    Message(char, i16),
    Option(&'static char, i16),
    Bar(Rect, i16),
}

pub enum Request {
    Message(char),
    Option(&'static char, i16),
    Progress(Rect, i32),
}

#[derive(Default)]
pub struct Receipt {
    pub layers: [Option<Entry>; 2],
    pub base: u32,
    pub digest: u32,
    pub windows: bool,
}

impl Receipt {
    pub fn clear(&mut self, restore: impl FnOnce(&Self) -> bool) {
        let saved = std::mem::take(&mut self.layers);
        if !restore(self) {
            self.layers = saved;
        }
    }

    fn propose(&self, request: Request, host: &Host) -> Option<(usize, Entry)> {
        let count = self.layers.iter().take_while(|p| p.is_some()).count();
        let last = count.checked_sub(1).and_then(|i| self.layers[i]);
        match request {
            Request::Message(key) => (count < 2).then_some((count, Entry::Message(key, i16::MIN))),
            Request::Option(widget, n) => {
                let old = match last {
                    Some(Entry::Option(w, _)) => Some(w),
                    _ => None,
                };
                let index = option_slot(count, old, widget)?;
                Some((index, Entry::Option(widget, n)))
            }
            Request::Progress(bounds, n) => {
                let Entry::Message(key, old) = last? else {
                    return None;
                };
                let n = i16::try_from(n).ok()?;
                if n == i16::MIN || n < old || host.measure(key) != bounds {
                    return None;
                }
                Some((count - 1, Entry::Message(key, n)))
            }
        }
    }
}

pub struct Replay {
    pub feed: Feed<Draw>,
    pub checked: Option<usize>,
    pub deferred: bool,
    pub parent: usize,
}

impl Replay {
    // A separate dialog uses the toolbar and both actions as its underlay.
    pub fn toolbar(&self, actions: &Self) -> (u32, u32) {
        let seed = actions
            .feed
            .frame
            .plans
            .popups
            .iter()
            .fold(0, |s, p| p.signature(s));
        let plans = &self.feed.frame.plans;
        match plans.popups.first() {
            Some(dialog) => (dialog.id, plans.list.signature(seed)),
            None => (plans.list.id, seed),
        }
    }

    pub fn used(&self) -> usize {
        self.parent + self.feed.frame.plans.charge()
    }

    pub fn capture(&mut self, index: usize, entries: &[Entry], host: &Host) -> Option<()> {
        if self.checked.is_some_and(|n| n > index) {
            self.checked = None;
        }
        let length = index + 1;
        if length > self.feed.frame.plans.popups.len() {
            // Both arrays are live until the moves have succeeded.
            if self.used() + slot_bytes(length.try_into().ok()?) > 24576 || !host.reserve(length) {
                return None;
            }
            let mut next = Vec::new();
            next.try_reserve_exact(length).ok()?;
            next.extend(std::mem::take(&mut self.feed.frame.plans.popups).into_vec());
            next.resize_with(length, Draw::default);
            self.feed.frame.plans.popups = next.into_boxed_slice();
        }
        self.feed.frame.plans.popups[index] = Draw::default();
        let budget = 24576usize.checked_sub(self.used())?;
        if budget == 0 {
            return None;
        }
        self.feed.frame.plans.popups[index] = host.record(entries, budget)?;
        Some(())
    }

    pub fn restore(&mut self, saved: &Receipt, host: &Host) -> Option<()> {
        self.deferred = false;
        let mut count = self.feed.frame.plans.popups.len();
        while let Some(Some(entry)) = saved.layers.get(count) {
            self.capture(count, &[*entry], host)?;
            count += 1;
        }
        if count != 0 && host.publish() {
            let seed = (self.checked == Some(0)).then_some(saved.base);
            if !self.feed.frame.check(saved.digest, host.pixel(), seed) {
                return None;
            }
            self.checked = Some(count);
        }
        Some(())
    }

    pub fn submit(&mut self, saved: &mut Receipt, request: Request, host: &Host) -> Option<()> {
        let (index, next) = saved.propose(request, host)?;
        let append = saved.layers[index].is_none();
        if self.deferred && index != 0 {
            self.restore(saved, host)?;
        }
        self.deferred = false;
        self.capture(index, &[next], host)?;
        let window = if saved.windows && index == 0 && self.checked == Some(0) {
            Some((saved.base, self.feed.frame.plans.popups[0].id))
        } else {
            None
        };
        let (digest, complete) = host.transfer(&mut self.feed, window, append, next)?;
        if complete && host.eligible(next) {
            saved.layers[index] = Some(next);
            saved.digest = digest;
            if host.publish() {
                print!(" publish");
            }
        }
        Some(())
    }
}

// The X4 caller supplies an aligned, validated byte window. Repaint in reverse
// order so that the first forward transfer can use the strip left in scratch.
pub fn outside(frame: &mut Frozen<Draw>, [x, y, w, h]: [usize; 4]) -> Option<u32> {
    let panel = frame.panel;
    if panel.height % ROWS != 0 {
        return None;
    }
    let mut hash = 2166136261u32;
    let mut mix = |v: u32| hash = (hash ^ v).wrapping_mul(16777619);
    for v in [x, y, w, h] {
        mix(v as u32);
    }
    for first in (0..panel.height).step_by(ROWS).rev() {
        let pixels = frame.band(first, ROWS)?;
        for (i, row) in pixels.chunks_exact(panel.stride).enumerate() {
            for (j, byte) in row.iter().enumerate() {
                if !(y..y + h).contains(&(first + i)) || !(x / 8..(x + w) / 8).contains(&j) {
                    mix(u32::from(*byte));
                }
            }
        }
    }
    Some(hash)
}
