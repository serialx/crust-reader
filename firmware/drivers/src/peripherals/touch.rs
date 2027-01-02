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
                if self == Self::Cst816 && y >= 800 {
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
                let points = raw[4..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(raw[0] as usize)
                    .map(|point| (le(&point[2..]) & 4095, le(point) & 4095));
                let home = points.clone().any(|p| p == (0x3a0, 32));
                for (x, y) in points {
                    if x >= 920 || (x == 0 && y == 0) || (home && x < 64) {
                        continue;
                    }
                    // InputManager.cpp:2117-2122,2164-2231. Convert portrait
                    // calibration to the native axes before profile trimming.
                    let native_x = (920 - u32::from(x)) * 767 / 920;
                    let native_y = 551 - u32::from(y.min(680)) * 551 / 680;
                    report.multi |= report.point.is_some();
                    report
                        .point
                        .get_or_insert([native_x as u16, native_y as u16]);
                }
                report.home = home && report.point.is_none();
                if raw[0] != 0 && !home && report.point.is_none() {
                    return None;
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
                let mut points = [[0u16; 2]; 4];
                for c in buf[7..].as_chunks::<10>().0.iter().take(count) {
                    if (c[1] >> 5) & 3 == 3 {
                        continue;
                    }
                    let bit = 1 << (c[1] & 31);
                    let p = [le(&c[2..]), le(&c[4..])];
                    if ids & bit != 0 || p[0] > 480 || p[1] > 800 {
                        return None;
                    }
                    points[ids.count_ones() as usize] = [480 - p[0], 800 - p[1]];
                    ids |= bit;
                }
                let live = ids.count_ones();
                report.multi = live > 1;
                report.point = (live > 0).then_some(points[0]);
                // InputManager.cpp:2546-2555. A distant edge echo on the
                // same row is a single contact at the inner point.
                if live == 2 {
                    let [a, b, ..] = points;
                    let edge = |x| !(32..=448).contains(&x);
                    if a[1].abs_diff(b[1]) < 30
                        && a[0].abs_diff(b[0]) > 150
                        && edge(a[0]) != edge(b[0])
                    {
                        report.point = Some(if edge(a[0]) { b } else { a });
                        report.multi = false;
                    }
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
    timeout: u32,
) -> Option<()> {
    for _ in 0..timeout {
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
    now: impl Fn() -> u32,
) -> Option<u8> {
    // InputManager.cpp:2356-2374. Drain reset reports before requesting
    // the mode, and retry if the descriptor read has no answer.
    let mut buf = [0; 128];
    for _ in 0..4 {
        if pin.is_high().ok()? {
            break;
        }
        d.delay_ms(100).await;
        tma_read(b, a, &mut buf).await;
    }
    let mut mode = 0;
    for _ in 0..3 {
        if b.write(a, &[1, 0]).await.is_none() {
            d.delay_ms(120).await;
            continue;
        }
        if wait_irq(pin, d, 500).await.is_some()
            && tma_read(b, a, &mut buf).await.is_some_and(|n| n >= 3)
        {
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
        b.write(a, &cmd).await;
        if wait_irq(pin, d, 500).await.is_some() {
            tma_read(b, a, &mut buf).await;
        }
    } else if mode != 0xf7 {
        return None;
    }
    // InputManager.cpp:2390-2439. A contact may precede the wake
    // response. A missed acknowledgement does not disable single touch.
    if b.write(a, &[5, 0, 0, 8]).await.is_some() {
        let start = now();
        while wait_irq(pin, d, 500u32.saturating_sub(now().wrapping_sub(start)))
            .await
            .is_some()
        {
            if tma_read(b, a, &mut buf).await.is_some_and(|n| n >= 5)
                && buf[2] == 0xf0
                && buf[3] & 3 == 0
                && buf[4] & 15 == 8
            {
                break;
            }
            d.delay_ms(1).await;
        }
    }
    if b.write(a, &[4, 0, 5, 0, 0x2f, 0, 2]).await.is_some() {
        let start = now();
        for _ in 0..8 {
            let remaining = 500u32.saturating_sub(now().wrapping_sub(start));
            if wait_irq(pin, d, remaining).await.is_none() {
                break;
            }
            if tma_read(b, a, &mut buf).await.is_some_and(|n| n >= 51)
                && buf[2] == 0x1f
                && buf[4] & 127 == 2
                && (1..=31).contains(&buf[50])
            {
                return Some(buf[50]);
            }
        }
    }
    Some(1)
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
    for attempt in 0..2 {
        clear(b, d, a).await?;
        b.write(a, &[224, 0]).await?;
        d.delay_ms(10).await;
        if attempt == 0 {
            d.delay_ms(30).await;
        }
        if b.read::<4>(a, 176).await == Some([90; 4]) {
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
    moved: bool,
    last_ms: u32,
    keys: u8,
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
    // InputManager.cpp:1522-1529,1766-1797,1864-1877,2446-2489.
    // Poll an active CST contact through IRQ-high, but leave a resting
    // TMA finger down until lift or the controller's three-second timeout.
    pub async fn scan(
        &mut self,
        source: (Controller, u8),
        b: &mut Bus<'_, impl I2c>,
        delay: &mut impl DelayNs,
        mut irq: Option<&mut impl embedded_hal::digital::InputPin>,
        g: &Geometry,
        now: u32,
    ) -> u8 {
        let (kind, addr) = source;
        let active = self.start.is_some() || self.home.is_some() || self.keys != 0;
        let mut ready = || {
            irq.as_deref_mut()
                .is_none_or(|p| p.is_low().unwrap_or(false))
        };
        let age = now.wrapping_sub(self.last_ms);
        if kind == Controller::Tma525 {
            if ready() {
                let mut confirm = None;
                for n in 0..16 {
                    if n > 0 && !ready() {
                        if let Some(left @ 1..=2) = confirm {
                            confirm = Some(left - 1);
                            delay.delay_ms(1).await;
                            continue;
                        }
                        break;
                    }
                    if let Some(r) = kind.poll(b, addr).await {
                        if r.point.is_some() {
                            confirm = None;
                            self.sample(g, r, now);
                        } else {
                            confirm.get_or_insert(2);
                        }
                    }
                }
                if confirm.is_some() {
                    self.sample(g, Report::default(), now);
                }
            } else if active && age >= 3000 {
                self.sample(g, Report::default(), now);
            }
        } else if active || !matches!(kind, Controller::Cst816 | Controller::Ft5x06) || ready() {
            if let Some(r) = kind.poll(b, addr).await {
                if kind == Controller::Gslx680 {
                    if r.home && self.start.is_some() {
                        return self.keys;
                    }
                    if r.point.is_some() {
                        self.home = None;
                    }
                }
                if kind == Controller::Cst816 && (r.keys != 0 || r.home) && self.start.is_some() {
                    self.suppress();
                }
                self.sample(g, r, now);
            } else if active
                && ((kind == Controller::Cst816 && age >= 100)
                    || (kind == Controller::Ft5x06 && age > 100))
            {
                self.sample(g, Report::default(), now);
            }
        }
        self.tick(now);
        self.keys
    }

    fn tick(&mut self, now: u32) {
        if let Some((_, t)) = self.start {
            self.events.held = now.wrapping_sub(t);
            if !self.blocked && !self.drag && !self.long && self.events.held >= 500 {
                self.long = true;
                self.events.flags |= LONG;
            }
        }
        if self.home.is_some_and(|t| now.wrapping_sub(t) >= 700) && !self.home_long {
            self.home_long = true;
            self.events.flags |= HOME_LONG;
        }
    }

    pub fn sample(&mut self, g: &Geometry, r: Report, now: u32) {
        self.last_ms = now;
        self.keys = r.keys;
        match (self.home, r.home) {
            (None, true) => {
                self.home = Some(now);
                self.home_long = false;
                self.events.flags |= HOME;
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
                self.moved = false;
                self.events.start = g.normalize(p);
                self.events.flags |= DOWN;
                (p, now)
            });
            self.last = p;
            self.events.end = g.normalize(p);
            self.events.held = now.wrapping_sub(t);
            self.blocked |= r.multi;
            if r.multi {
                self.events.flags &= !(DOWN | LONG);
            }
            let distance = start[0].abs_diff(p[0]).max(start[1].abs_diff(p[1]));
            self.drag |= distance > 28;
            self.moved |= distance >= 60;
            if !self.blocked {
                self.events.flags |= HELD;
                if !self.drag {
                    self.events.flags |= CANDIDATE;
                }
            }
        } else if let Some((start, t)) = self.start.take() {
            self.events.held = now.wrapping_sub(t);
            self.events.flags |= RELEASE;
            if !self.blocked {
                let delta = start[0]
                    .abs_diff(self.last[0])
                    .max(start[1].abs_diff(self.last[1]));
                if !self.moved {
                    self.events.flags |= TAP;
                } else if delta >= 60 && self.events.held <= 700 {
                    self.events.flags |= SWIPE;
                }
            }
        }
        self.tick(now);
    }
}
