//! InputManager.cpp. Each transport distinguishes a missing report from
//! a reported lift. Never manufacture a tap from an incomplete transfer.
use super::*;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub point: Option<[u16; 2]>,
    pub multi: bool,
    pub home: bool,
    pub keys: u8,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Controller {
    Gt911,
    Ft5x06,
    Gslx680,
    Cst816,
    Tma525,
}
impl Controller {
    pub fn select(kind: u8) -> Option<Self> {
        match kind {
            2 => Some(Self::Gt911),
            3 => Some(Self::Ft5x06),
            5 => Some(Self::Gslx680),
            6 => Some(Self::Cst816),
            7 => Some(Self::Tma525),
            _ => None,
        }
    }
    pub async fn poll(self, b: &mut Bus<'_, impl I2c>, a: u8) -> Option<Report> {
        let mut report = Report::default();
        match self {
            // InputManager.cpp:3165-3316. Both supported GT911 boards
            // put coordinates at byte zero and acknowledge even a lift.
            Self::Gt911 => {
                let mut status = [0];
                b.0.write_read(a, &[0x81, 0x4e], &mut status).await.ok()?;
                if status[0] & 128 == 0 {
                    return None;
                }
                let n = usize::from(status[0] & 15).min(4);
                report.home = status[0] & 16 != 0;
                report.multi = n > 1;
                if n != 0 {
                    let mut pts = [0; 32];
                    if b.0
                        .write_read(a, &[0x81, 0x50], &mut pts[..n * 8])
                        .await
                        .is_err()
                    {
                        b.write(a, &[0x81, 0x4e, 0]).await;
                        return None;
                    }
                    report.point = Some([le(&pts), le(&pts[2..])]);
                }
                b.write(a, &[0x81, 0x4e, 0]).await?;
            }
            // InputManager.cpp:1766-1847,1849-1936.
            Self::Ft5x06 | Self::Cst816 => {
                let [n, xh, xl, yh, yl] = b.read(a, 2).await?;
                if n & 15 == 0 || (self == Self::Cst816 && xh >> 6 == 1) {
                    return Some(report);
                }
                let x = u16::from_be_bytes([xh & 15, xl]);
                let y = u16::from_be_bytes([yh & 15, yl]);
                if self == Self::Cst816 && y >= 700 {
                    if (860..=940).contains(&y) && x < 480 {
                        if x < 160 {
                            report.home = true;
                        } else {
                            report.keys = if x < 320 { 32 } else { 16 };
                        }
                    }
                } else {
                    report.point = Some([x, y]);
                }
            }
            // InputManager.cpp:2124-2189. Separate the off-glass Home code.
            Self::Gslx680 => {
                let raw = b.read::<24>(a, 128).await?;
                for point in raw[4..].as_chunks::<4>().0.iter().take(raw[0] as usize) {
                    let (x, y) = (le(&point[2..]) & 4095, le(point) & 4095);
                    if [x, y] == [0x3a0, 32] {
                        report.home = true;
                        continue;
                    }
                    if x > 779 || y > 553 {
                        continue;
                    }
                    report.multi |= report.point.is_some();
                    report.point.get_or_insert([x, y]);
                }
            }
            // InputManager.cpp:2490-2545.
            Self::Tma525 => {
                let mut buf = [0; 128];
                let bytes = tma_read(b, a, &mut buf).await?;
                if bytes < 7 || buf[2] != 1 {
                    return None;
                }
                let count = usize::from(buf[5] & 31);
                if count > 4 || bytes < 7 + 10 * count {
                    return None;
                }
                let mut ids = 0u32;
                for c in buf[7..].as_chunks::<10>().0.iter().take(count) {
                    if (c[1] >> 5) & 3 == 3 {
                        continue;
                    }
                    let bit = 1 << (c[1] & 31);
                    let p = [le(&c[2..]), le(&c[4..])];
                    if ids & bit != 0 || p[0] > 479 || p[1] > 799 {
                        return None;
                    }
                    ids |= bit;
                    report.multi |= report.point.is_some();
                    report.point.get_or_insert(p);
                }
            }
        }
        Some(report)
    }
}

fn le(pair: &[u8]) -> u16 {
    u16::from_le_bytes([pair[0], pair[1]])
}

pub async fn ft_start(b: &mut Bus<'_, impl I2c>, a: u8) -> Option<()> {
    b.write(a, &[0, 0]).await?;
    b.read::<6>(a, 0xa3).await?;
    b.write(a, &[0xa4, 0]).await
}

// InputManager.cpp:2298-2313. Two separate reads, both with STOP.
async fn tma_read(b: &mut Bus<'_, impl I2c>, a: u8, buf: &mut [u8; 128]) -> Option<usize> {
    let mut length = [0; 2];
    b.0.read(a, &mut length).await.ok()?;
    let n = usize::from(le(&length));
    if n < 2 {
        return None;
    }
    b.0.read(a, &mut buf[..n.min(128)]).await.ok()?;
    (n <= 128).then_some(n)
}
async fn wait_irq(
    pin: &mut impl embedded_hal::digital::InputPin,
    d: &mut impl DelayNs,
) -> Option<()> {
    for _ in 0..500 {
        if pin.is_low().ok()? {
            return Some(());
        }
        d.delay_ms(1).await;
    }
    None
}
pub async fn tma_start(
    b: &mut Bus<'_, impl I2c>,
    d: &mut impl DelayNs,
    pin: &mut impl embedded_hal::digital::InputPin,
    a: u8,
) -> Option<()> {
    let mut buf = [0; 128];
    if pin.is_low().ok()? {
        d.delay_ms(100).await;
        tma_read(b, a, &mut buf).await;
    }
    let mut mode = 0;
    for _ in 0..3 {
        if b.write(a, &[1, 0]).await.is_none() {
            d.delay_ms(120).await;
            continue;
        }
        if wait_irq(pin, d).await.is_some() && tma_read(b, a, &mut buf).await? >= 3 {
            mode = buf[2];
            if mode != 0 {
                break;
            }
        }
    }
    if mode == 0xff {
        // InputManager.cpp:2325-2332,2374-2387. Launch application.
        let mut cmd = [4, 0, 11, 0, 64, 0, 1, 59, 0, 0, 0, 0, 23];
        let mut crc = 0xffff_u16;
        for byte in &cmd[6..10] {
            crc ^= u16::from(*byte) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 != 0 {
                    (crc << 1) ^ 0x1021
                } else {
                    crc << 1
                };
            }
        }
        cmd[10..12].copy_from_slice(&crc.to_le_bytes());
        b.write(a, &cmd).await?;
        wait_irq(pin, d).await?;
        tma_read(b, a, &mut buf).await?;
    } else if mode != 0xf7 {
        return None;
    }
    b.write(a, &[5, 0, 0, 8]).await?;
    wait_irq(pin, d).await?;
    if tma_read(b, a, &mut buf).await? < 5 || buf[2] != 0xf0 || buf[3] & 3 != 0 || buf[4] & 15 != 8
    {
        return None;
    }
    b.write(a, &[4, 0, 5, 0, 0x2f, 0, 2]).await?;
    wait_irq(pin, d).await?;
    tma_read(b, a, &mut buf).await?;
    Some(())
}

async fn clear(b: &mut Bus<'_, impl I2c>, d: &mut impl DelayNs, a: u8) -> Option<()> {
    for (bytes, ms) in [
        (&[0xe0, 0x88][..], 20),
        (&[0xe4, 4], 10),
        (&[0xbc, 0, 0, 0, 0], 10),
    ] {
        b.write(a, bytes).await?;
        d.delay_ms(ms).await;
    }
    Some(())
}
// InputManager.cpp:1966-1996,2031-2114. The table is a register and
// four little-endian bytes per entry. Select pages with a single byte.
pub async fn gsl_start(
    b: &mut Bus<'_, impl I2c>,
    d: &mut impl DelayNs,
    a: u8,
    program: &[u8],
) -> Option<()> {
    if program.is_empty() || !program.len().is_multiple_of(5) {
        return None;
    }
    b.byte(a, 240).await;
    d.delay_ms(2).await;
    b.write(a, &[240, 18]).await?;
    d.delay_ms(2).await;
    b.byte(a, 240).await?;
    for round in 0..2 {
        for [r, v, ms] in [[224, 136, 20], [128, 3, 5], [228, 4, 5], [224, 0, 20]] {
            b.write(a, &[r, v]).await?;
            d.delay_ms(u32::from(ms)).await;
        }
        clear(b, d, a).await?;
        if round == 0 {
            clear(b, d, a).await?;
        }
    }
    let mut words = program.as_chunks::<5>().0.iter().peekable();
    let mut bytes = [0; 65];
    while let Some(word) = words.next() {
        if word[0] == 0xf0 {
            b.write(a, &word[..2]).await?;
            continue;
        }
        bytes[..5].copy_from_slice(word);
        let mut n = 5;
        while n < 65
            && words
                .peek()
                .is_some_and(|p| p[0] != 0xf0 && p[0] as usize == word[0] as usize + n - 1)
        {
            bytes[n..n + 4].copy_from_slice(&words.next()?[1..]);
            n += 4;
        }
        b.write(a, &bytes[..n]).await?;
    }
    b.write(a, &[224, 0]).await?;
    d.delay_ms(10).await;
    for _ in 0..2 {
        clear(b, d, a).await?;
        b.write(a, &[224, 0]).await?;
        d.delay_ms(10).await;
        d.delay_ms(30).await;
        if b.read::<4>(a, 176).await? == [90; 4] {
            return Some(());
        }
    }
    None
}

pub struct Geometry {
    pub min: [u16; 2],
    pub max: [u16; 2],
    pub swap: bool,
    pub flip: [bool; 2],
}
impl Geometry {
    pub fn map(&self, mut point: [u16; 2]) -> [u16; 2] {
        if self.swap {
            point.swap(0, 1);
        }
        core::array::from_fn(|i| {
            let p = point[i].clamp(self.min[i], self.max[i]);
            if self.flip[i] {
                self.max[i] - p
            } else {
                p - self.min[i]
            }
        })
    }
    pub fn normalize(&self, p: [u16; 2]) -> [f32; 2] {
        core::array::from_fn(|i| {
            f32::from(p[i]) / f32::from(self.max[i].saturating_sub(self.min[i]).max(1))
        })
    }
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct Events {
    pub flags: u32,
    pub held: u32,
    pub start: [f32; 2],
    pub end: [f32; 2],
}
pub const DOWN: u32 = 1;
pub const TAP: u32 = 2;
pub const LONG: u32 = 4;
pub const HELD: u32 = 8;
pub const SWIPE: u32 = 16;
pub const RELEASE: u32 = 32;
pub const HOME: u32 = 64;
pub const HOME_TAP: u32 = 128;
pub const HOME_LONG: u32 = 256;
pub const CANDIDATE: u32 = 512;
#[derive(Default)]
pub struct Gesture {
    start: Option<([u16; 2], u32)>,
    last: [u16; 2],
    home: Option<u32>,
    home_long: bool,
    blocked: bool,
    drag: bool,
    long: bool,
    events: Events,
}
impl Gesture {
    pub fn suppress(&mut self) {
        self.blocked = true;
        self.events.flags &= !(TAP | HELD | LONG | CANDIDATE | SWIPE);
    }
    pub fn take(&mut self) -> Events {
        let e = self.events;
        self.events.flags &= HELD | CANDIDATE;
        e
    }
    pub fn sample(&mut self, g: &Geometry, r: Report, now: u32) {
        match (self.home, r.home) {
            (None, true) => {
                self.home = Some(now);
                self.home_long = false;
                self.events.flags |= HOME;
            }
            (Some(t), true) if !self.home_long && now.wrapping_sub(t) >= 700 => {
                self.home_long = true;
                self.events.flags |= HOME_LONG;
            }
            (Some(_), false) => {
                self.home = None;
                if !self.home_long {
                    self.events.flags |= HOME_TAP;
                }
            }
            _ => {}
        }
        self.events.flags &= !(HELD | CANDIDATE);
        if let Some(raw) = r.point {
            let p = g.map(raw);
            let &mut (start, t) = self.start.get_or_insert_with(|| {
                self.blocked = false;
                self.long = false;
                self.drag = false;
                self.events.start = g.normalize(p);
                self.events.flags |= DOWN;
                (p, now)
            });
            self.last = p;
            self.events.end = g.normalize(p);
            self.events.held = now.wrapping_sub(t);
            self.blocked |= r.multi;
            self.drag |= start[0].abs_diff(p[0]).max(start[1].abs_diff(p[1])) > 28;
            if !self.blocked {
                self.events.flags |= HELD;
                if !self.drag {
                    self.events.flags |= CANDIDATE;
                    if !self.long && self.events.held >= 500 {
                        self.long = true;
                        self.events.flags |= LONG;
                    }
                }
            }
        } else if let Some((start, t)) = self.start.take() {
            self.events.held = now.wrapping_sub(t);
            self.events.flags |= RELEASE;
            if !self.blocked && !self.long {
                let delta = start[0]
                    .abs_diff(self.last[0])
                    .max(start[1].abs_diff(self.last[1]));
                if delta < 60 {
                    self.events.flags |= TAP;
                } else if self.events.held <= 700 {
                    self.events.flags |= SWIPE;
                }
            }
        }
    }
}
