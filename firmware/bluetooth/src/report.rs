//! HID usages and byte edges consumed by the existing page-turner router.
//! Timing and raw identities follow BleKeyboardHost::onReportIngest.
use heapless::Deque;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(C)]
pub struct Key {
    pub keycode: u8,
    pub mods: u8,
    pub pressed: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(C)]
pub struct Edge {
    pub id: u8,
    pub index: u8,
    pub value: u8,
    pub pressed: bool,
    pub keycode: u8,
    pub mods: u8,
    pub was_rest: bool,
    pub at_ms: u32,
}

#[derive(Clone, Copy, Default)]
pub struct Layout {
    keyboard: bool,
    consumer: bool,
    bare: Option<Bare>,
}

#[derive(Clone, Copy)]
struct Bare {
    id: u8,
    width: usize,
    len: usize,
}

impl Layout {
    pub fn parse(map: &[u8]) -> Self {
        Self {
            keyboard: map.windows(2).any(|w| w == [5, 7]),
            consumer: map.windows(2).any(|w| w == [5, 12]),
            bare: bare_keys(map),
        }
    }

    pub(crate) fn boot(&mut self) {
        self.bare = None;
    }

    fn width(self, id: u8, len: usize) -> Option<usize> {
        self.bare
            .filter(|b| b.id == id && b.len == len)
            .map(|b| b.width)
    }
}

// A single Data,Array input on the keyboard page has no modifier prefix.
// Reject ambiguous maps instead of shifting the buttons on those remotes.
fn bare_keys(mut map: &[u8]) -> Option<Bare> {
    let (mut page, mut size, mut count, mut id) = (0, 0, 0, 0);
    let mut found = None;
    while let Some((&tag, rest)) = map.split_first() {
        let n = [0, 1, 2, 4][usize::from(tag & 3)];
        let (bytes, tail) = rest.split_at_checked(n)?;
        map = tail;
        let mut data = [0; 4];
        data[..n].copy_from_slice(bytes);
        let value = u32::from_le_bytes(data);
        match tag & 0xfc {
            0x04 => page = value,
            0x74 => size = value,
            0x94 => count = value,
            0x84 => id = value as u8,
            0xa4 | 0xb4 => return None,
            0x80 if found.is_none()
                && value == 0
                && page == 7
                && matches!(size, 8 | 16)
                && count <= 64
                && count * size >= 56 =>
            {
                found = Some(Bare {
                    id,
                    width: size as usize / 8,
                    len: (count * size / 8) as usize,
                });
            }
            0x80 => return None,
            _ if tag == 0xfe => return None,
            _ => {}
        }
    }
    found
}

#[derive(Clone, Copy, Default)]
struct Rest {
    id: u8,
    frames: u8,
    previous: [u8; 8],
    idle: Option<[u8; 8]>,
}

impl Rest {
    fn observe(&mut self, bytes: [u8; 8]) -> u32 {
        let adds = bytes.iter().zip(self.previous).any(|(n, p)| n & !p != 0);
        let clears = bytes.iter().zip(self.previous).any(|(n, p)| p & !n != 0);
        if clears && !adds {
            self.idle = Some(bytes);
        } else if adds && !clears && self.frames == 1 {
            self.idle = Some(self.previous);
        }
        self.frames = self.frames.saturating_add(1);
        self.previous = bytes;
        bytes
            .into_iter()
            .zip(self.idle.unwrap_or_default())
            .enumerate()
            .find(|(_, (n, p))| n != p)
            .map_or(0, |(i, (n, _))| {
                u32::from_le_bytes([n, i as u8, self.id, 0])
            })
    }
}

#[derive(Default)]
pub struct Reports {
    layout: Layout,
    keys: Deque<Key, 15>,
    edges: Deque<Edge, 16>,
    previous: [u8; 6],
    generic: u8,
    rests: [Rest; 4],
    last: u32,
    held: u32,
    repeats: u8,
    dropped: bool,
    guessed: bool,
}

const SILENCE: u32 = 150;

impl Reports {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    pub fn key(&mut self) -> Option<Key> {
        self.keys.pop_front()
    }
    pub fn edge(&mut self) -> Option<Edge> {
        self.edges.pop_front()
    }

    pub fn poll(&mut self, now: u32) {
        if now.wrapping_sub(self.last) > SILENCE {
            self.previous = [0; 6];
            self.generic = 0;
            if self.repeats > 1 {
                self.release(self.last, false);
            }
        }
    }

    fn emit(&mut self, usage: u8, mods: u8, first: &mut Key) {
        let key = Key {
            keycode: usage,
            mods,
            pressed: true,
        };
        if !first.pressed {
            *first = key;
        }
        let _ = self.keys.push_back(key);
    }

    fn decode(&mut self, id: u8, bytes: &[u8]) -> (Key, bool) {
        let mut first = Key::default();
        if bytes.len() >= 7 {
            let mut keys = [0; 6];
            let mut mods = 0;
            if let Some(width) = self.layout.width(id, bytes.len()) {
                let slots = bytes
                    .chunks_exact(width)
                    .filter(|s| s[0] != 0 && (width == 1 || s[1] == 0));
                for (dest, slot) in keys.iter_mut().zip(slots) {
                    *dest = slot[0];
                }
            } else {
                mods = bytes[0];
                let offset = if bytes.len() == 7 { 1 } else { 2 };
                keys.copy_from_slice(&bytes[offset..offset + 6]);
            }
            for usage in keys {
                if usage > 1 && !self.previous.contains(&usage) {
                    self.emit(usage, mods, &mut first);
                }
            }
            self.previous = keys;
            if first.pressed {
                self.generic = 0;
            }
            if keys.iter().any(|&k| k > 1) || (self.layout.keyboard && !self.layout.consumer) {
                return (first, false);
            }
        }
        let hint = if self.layout.keyboard {
            Some(2)
        } else if self.layout.consumer {
            Some(1)
        } else {
            None
        };
        let index = hint
            .filter(|&i| bytes.get(i).is_some_and(|&v| v != 0))
            .or_else(|| bytes.iter().take(8).position(|&v| v != 0))
            .unwrap_or(0);
        let code = bytes[index];
        let old = core::mem::replace(&mut self.generic, code);
        let axis = index == 0 && bytes.len() >= 5;
        if axis {
            // The final axis position arrives on release, after the ramp.
            if code != 0 && code != old && code & !old == 0 {
                let zone = |i: usize| match u16::from_le_bytes([bytes[i], bytes[i + 1]]) {
                    ..1700 => 0,
                    1700..=2300 => 1,
                    _ => 2,
                };
                let pair = zone(1) * 3 + zone(3);
                if pair != 4 {
                    self.emit(0x40 + pair, 0, &mut first);
                }
            }
        } else if code & !old != 0 {
            self.emit(code, 0, &mut first);
        }
        (first, axis)
    }

    fn push(
        &mut self,
        code: u32,
        at_ms: u32,
        key: Key,
        pressed: bool,
        was_rest: bool,
        reserve: usize,
    ) -> bool {
        if self.edges.len() + reserve >= self.edges.capacity() {
            return false;
        }
        let [value, index, id, _] = code.to_le_bytes();
        self.edges
            .push_back(Edge {
                id,
                index,
                value,
                pressed,
                keycode: key.keycode,
                mods: key.mods,
                was_rest,
                at_ms,
            })
            .is_ok()
    }

    fn release(&mut self, time: u32, was_rest: bool) {
        if self.held != 0 && !self.dropped {
            self.push(self.held, time, Key::default(), false, was_rest, 0);
        }
        self.held = 0;
        self.repeats = 0;
        self.dropped = false;
    }

    pub fn ingest(&mut self, report_id: u8, data: &[u8], now: u32) {
        if data.is_empty() {
            return;
        }
        let (id, p) = if data.len() == 9 {
            (data[0], &data[1..])
        } else {
            (report_id, data)
        };
        let (first, axis) = self.decode(report_id, p);
        let mut bytes = [0; 8];
        let n = p.len().min(8);
        bytes[..n].copy_from_slice(&p[..n]);
        if n >= 7 && self.layout.width(id, p.len()).is_none() {
            bytes[0] = 0;
        }
        let slot = self
            .rests
            .iter()
            .position(|r| r.frames == 0 || r.id == id)
            .unwrap_or(3);
        let rest = &mut self.rests[slot];
        if rest.id != id {
            *rest = Rest {
                id,
                ..Rest::default()
            };
        }
        let raw = rest.observe(bytes);
        let guessed = rest.idle.is_none();
        let code = if axis { 0 } else { raw };
        let last = core::mem::replace(&mut self.last, now);
        let again = code != 0 && code == self.held && now.wrapping_sub(last) > SILENCE;
        if self.held != code || again {
            let [value, index, held_id, _] = self.held.to_le_bytes();
            let was_rest = !again
                && self.guessed
                && self
                    .rests
                    .iter()
                    .any(|r| r.id == held_id && r.idle.is_some_and(|b| b[index as usize] == value));
            self.release(if again { last } else { now }, was_rest);
            if code != 0 {
                self.held = code;
                self.guessed = guessed;
                self.repeats = 1;
                self.dropped = !self.push(code, now, first, true, false, 1);
                return;
            }
        } else if code != 0 {
            self.repeats = self.repeats.saturating_add(1);
        }
        if first.pressed {
            let open = usize::from(self.held != 0 && !self.dropped);
            let tap = 0xffff00 | u32::from(first.keycode);
            if self.push(tap, now, first, true, false, 1 + open) {
                self.push(tap, now, Key::default(), false, false, open);
            }
        }
    }
}
