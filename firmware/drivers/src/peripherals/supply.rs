//! BatteryMonitor.cpp:293-570 and BoardConfig/include/{Axp2101,
//! MetalioEInk4Board, M5Ioe1, M5Pm1, PaperMonoBoard}.h.
use super::*;

/// CW2017 on X4 Pro and Classic. Never replace a profile after a read error.
pub async fn cw2017(
    b: &mut Bus<'_, impl I2c>,
    delay: &mut impl DelayNs,
    addr: u8,
    profile: &[u8; 80],
) -> Option<()> {
    let normal = b.byte(addr, 8).await? == 0;
    let ready = b.byte(addr, 0).await? & 0xfd == 0x0d;
    let mut same = b.byte(addr, 11).await? & 128 != 0;
    if same {
        for (i, byte) in profile.iter().enumerate() {
            if b.byte(addr, 16 + i as u8).await? != *byte {
                same = false;
                break;
            }
        }
    }
    if !same {
        for (i, byte) in profile.iter().enumerate() {
            b.write(addr, &[16 + i as u8, *byte]).await?;
        }
        b.write(addr, &[11, 128]).await?;
        delay.delay_ms(20).await;
    }
    if same && normal && ready && b.byte(addr, 4).await? <= 100 {
        return Some(());
    }
    for mode in [0xf0, 0x30, 0] {
        b.write(addr, &[8, mode]).await?;
        delay.delay_ms(20).await;
    }
    for _ in 0..50 {
        if b.byte(addr, 0).await.is_some_and(|v| v & 0xfd == 0x0d) {
            for _ in 0..30 {
                if b.byte(addr, 4).await.is_some_and(|v| v <= 100) {
                    return Some(());
                }
                delay.delay_ms(100).await;
            }
            return None;
        }
        delay.delay_ms(20).await;
    }
    None
}

async fn resident(b: &mut Bus<'_, impl I2c>, addr: u8) -> Option<[u8; 64]> {
    let mut image = [0; 64];
    for (i, part) in image.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        part.copy_from_slice(&b.read::<8>(addr, 16 + i as u8 * 8).await?);
    }
    Some(image)
}

pub async fn cw2015(
    b: &mut Bus<'_, impl I2c>,
    delay: &mut impl DelayNs,
    addr: u8,
    profile: &[u8; 64],
) -> Option<()> {
    if b.byte(addr, 10).await? & 0xc0 == 0xc0 {
        b.write(addr, &[10, 0]).await?;
    }
    if &resident(b, addr).await? == profile {
        return Some(());
    }
    let cfg = b.byte(addr, 8).await?;
    let mode = b.byte(addr, 10).await?;
    for (i, byte) in profile.iter().enumerate() {
        b.write(addr, &[16 + i as u8, *byte]).await?;
    }
    b.program(addr, &[[8, cfg | 2], [10, mode | 15]]).await?;
    delay.delay_ms(20).await;
    b.write(addr, &[10, mode & 0xf0]).await?;
    let same = resident(b, addr).await? == *profile;
    (b.byte(addr, 8).await? & 2 != 0 && same).then_some(())
}

pub async fn percentage(b: &mut Bus<'_, impl I2c>, addr: u8, gauge: u8) -> Option<u16> {
    let value = match gauge {
        0 => u16::from_le_bytes(b.read(addr, 0x2c).await?).min(100),
        1 => {
            if b.byte(addr, 8).await? != 0 || b.byte(addr, 0).await? & 0xfd != 0x0d {
                return None;
            }
            u16::from(b.byte(addr, 4).await?)
        }
        2 => u16::from(b.byte(addr, 0xa4).await?),
        3 => {
            let v = b.read::<7>(addr, 2).await?;
            if b.byte(addr, 10).await? & 0xc0 == 0xc0 {
                return None;
            }
            let mv = (u32::from(u16::from_be_bytes([v[0] & 63, v[1]])) * 305 + 500) / 1000;
            let soc = u16::from_be_bytes([v[2], v[3]]);
            if !(2500..=4500).contains(&mv) || soc > 0x6400 {
                return None;
            }
            ((soc + 128) / 256 + 1).min(100)
        }
        _ => return None,
    };
    (value <= 100).then_some(value)
}

// BatteryMonitor.cpp:44-54,594-617,655-702,839-869. Only read from
// AW32001. Never apply the SGM41562 sequence to the alternate device.
pub async fn charger(b: &mut Bus<'_, impl I2c>, primary: u8) -> Option<u8> {
    if b.byte(primary, 8).await.is_none() {
        return (b.byte(0x49, 10).await? == 0x49).then_some(0x49);
    }
    if b.byte(primary, 11).await? != 0 {
        return Some(primary);
    }
    for [r, m, v] in [
        [5, 0x60, 0],
        [2, 127, 0x3e],
        [6, 128, 128],
        [1, 8, 0],
        [4, 0xfe, 0xaa],
        [12, 2, 0],
        [13, 0xf8, 0x48],
    ] {
        let old = b.byte(primary, r).await?;
        let next = (old & !m) | (v & m);
        if next != old {
            b.write(primary, &[r, next]).await?;
        }
    }
    Some(primary)
}

pub fn picco(mut readings: [u16; 3], status: u8) -> u16 {
    readings.sort_unstable();
    let mv = readings[1].saturating_mul(2);
    let curve = if matches!(status >> 3 & 3, 1 | 2) {
        [
            4305, 4305, 4300, 4290, 4235, 4187, 4124, 4078, 4045, 4013, 3984, 3961, 3941, 3923,
            3906, 3894, 3876, 3840, 3805, 3760, 3500,
        ]
    } else {
        [
            4305, 4229, 4171, 4118, 4065, 4019, 3955, 3915, 3876, 3841, 3812, 3786, 3764, 3745,
            3730, 3717, 3697, 3667, 3636, 3565, 3300,
        ]
    };
    if mv >= curve[0] {
        return 100;
    }
    for (i, pair) in curve.windows(2).enumerate() {
        let (hi, lo) = (pair[0], pair[1]);
        if mv >= lo {
            let span = if hi == curve[0] {
                5 * (i as u16 + 1)
            } else {
                5
            };
            return 95 - 5 * i as u16 + span * (mv - lo) / (hi - lo);
        }
    }
    0
}

pub async fn axp2101(b: &mut Bus<'_, impl I2c>, enabled: bool) -> Option<()> {
    if enabled {
        b.modify(0x34, 0x30, 1, 1).await?;
        b.modify(0x34, 0xa2, 1, 1).await?;
        b.modify(0x34, 0x94, 31, 28).await?;
    }
    b.modify(0x34, 0x90, 4, if enabled { 4 } else { 0 }).await
}

impl<I: I2c> Bus<'_, I> {
    async fn word(&mut self, a: u8, r: u8) -> Option<u16> {
        Some(u16::from_le_bytes(self.read(a, r).await?))
    }
    async fn put(&mut self, a: u8, r: u8, v: u16) -> Option<()> {
        let [l, h] = v.to_le_bytes();
        self.write(a, &[r, l, h]).await
    }
    pub async fn expander(&mut self, a: u8, r: u8, mask: u16, on: bool) -> Option<()> {
        let old = self.word(a, r).await?;
        self.put(a, r, if on { old | mask } else { old & !mask })
            .await
    }
}

pub async fn metalio(b: &mut Bus<'_, impl I2c>, delay: &mut impl DelayNs) -> Option<()> {
    let (outputs, inputs) = (0x0a72, 0x1180);
    let latch = b.word(32, 2).await?;
    let config = b.word(32, 6).await?;
    let polarity = b.word(32, 4).await?;
    b.put(32, 2, (latch & !outputs) | 0x840).await?;
    b.put(32, 6, (config & !outputs) | inputs).await?;
    b.put(32, 4, polarity & !inputs).await?;
    b.expander(32, 2, 32, true).await?;
    delay.delay_ms(10).await;
    b.expander(32, 2, 512, true).await?;
    delay.delay_ms(120).await;
    Some(())
}
pub async fn metalio_off(b: &mut Bus<'_, impl I2c>, delay: &mut impl DelayNs) -> Option<()> {
    // MetalioEInk4Board.h:150-152,168-177. Clear both AMP_SELECT and
    // AMP_ENABLE before holding the main and screen/card supplies up.
    for (mask, on) in [(2, false), (16, false), (64, true), (32, true)] {
        b.expander(32, 2, mask, on).await?;
    }
    for _ in 0..25 {
        for level in [true, false] {
            // A missed edge must not cancel the remaining power pulses.
            let _ = b.expander(32, 2, 2048, level).await;
            delay.delay_ms(100).await;
        }
    }
    b.expander(32, 2, 2048, true).await
}

pub const PM: u8 = 0x6e;

/// M5Ioe1.h:76-155, PaperMonoBoard.h:42-70. Enable GPIO outputs only
/// after initializing the latches. Return the responding IOE1 address.
pub async fn paper(b: &mut Bus<'_, impl I2c>, delay: &mut impl DelayNs) -> Option<u8> {
    b.byte(PM, 5).await?;
    b.byte(PM, 0x18).await?;
    b.write(PM, &[5, 0]).await?;
    b.modify(PM, 0x49, 0x81, 1).await?;
    b.byte(PM, 0x49).await?;
    b.modify(PM, 6, 16, 0).await?;
    for _ in 0..80 {
        for a in [0x6f, 0x4f] {
            if b.word(a, 0).await.is_none() {
                continue;
            }
            b.write(a, &[0x23, 0]).await?;
            b.write(a, &[0x1b, 0, 0]).await?;
            b.write(a, &[0x1d, 0, 0]).await?;
            const OUT: u16 = 0x39b4;
            for (r, clear, set) in [
                (5, OUT, 0),
                (9, OUT, 1),
                (11, OUT | 1, 0),
                (19, OUT, 0),
                (3, 1, OUT),
            ] {
                let old = b.word(a, r).await?;
                b.put(a, r, (old & !clear) | set).await?;
            }
            b.expander(a, 5, 1 << 13, true).await?;
            delay.delay_ms(10).await;
            b.expander(a, 5, 4, true).await?;
            return Some(a);
        }
        delay.delay_ms(25).await;
    }
    None
}

/// BatteryMonitor.cpp:600-606. The cable and charge phase are separate
/// bits. Do not retain a stale charging indication on an I2C failure.
pub fn charge_state(status: Option<u8>) -> u8 {
    match status {
        Some(s) if s & 2 != 0 => 2 + u8::from(matches!((s >> 3) & 3, 1 | 2)),
        _ => 0,
    }
}
