//! FrontlightManager.cpp:53-81,318-400,538-599,624-678.
use super::*;

pub fn split(total: u16, warmth: u8) -> [u16; 2] {
    let warm = ((u32::from(total) * u32::from(warmth.min(100)) + 50) / 100) as u16;
    [total - warm, warm]
}

pub fn pwm(percent: u8, warmth: u8, gamma: &[u16; 101]) -> [u16; 2] {
    let pct = percent.min(100);
    let duty = (1023 * u32::from(gamma[pct as usize]) + 32767) / 65535;
    split((duty as u16).max(u16::from(pct > 0)), warmth)
}

pub fn motor(enabled: bool, gain: u8, level: u8) -> u16 {
    if enabled {
        (u16::from(level) * u16::from(gain) + 127) / 255
    } else {
        0
    }
}

pub async fn paper_setup(b: &mut Bus<'_, impl I2c>) -> Option<()> {
    b.modify(0x6e, 0x13, 8, 0).await?;
    b.modify(0x6e, 0x16, 0xc0, 0xc0).await?;
    b.write(0x6e, &[0x34, 0x88, 0x13]).await
}
pub async fn paper(b: &mut Bus<'_, impl I2c>, percent: u8) -> Option<()> {
    let p = u32::from(percent.min(100));
    let duty = (p * p * 4095 / 10000).max(u32::from(p > 0)) as u16;
    let [lo, hi] = duty.to_le_bytes();
    b.write(0x6e, &[0x30, lo, hi | if p > 0 { 16 } else { 0 }])
        .await
}

async fn setup(b: &mut Bus<'_, impl I2c>, a: u8) -> Option<()> {
    b.write(a, &[0x50, 3]).await?;
    b.modify(a, 1, 7, 0).await?;
    b.write(a, &[2, 0x38]).await
}

/// HalSystem.cpp:137-147. The About page and the unlit variant check
/// use the same three factory bytes, most significant byte first.
pub fn eego_uid(mac: [u8; 6]) -> u32 {
    u32::from_be_bytes([0, mac[3], mac[4], mac[5]])
}

pub fn eego_lit(id: u32) -> bool {
    !matches!(id, 0xbb0408 | 0xbb040c | 0xbb0418)
}

pub async fn eego(
    b: &mut Bus<'_, impl I2c>,
    delay: &mut impl DelayNs,
    init: bool,
    level: u8,
    warm: u8,
    offsets: &[f32; 101],
) -> Option<()> {
    let a = 0x36;
    if level == 0 {
        if !init {
            b.program(a, &[[3, 0], [4, 0]]).await?;
        }
        return Some(());
    }
    if init {
        delay.delay_ms(2).await;
        b.write(a, &[]).await?;
        setup(b, a).await?;
        b.modify(a, 5, 31, 16).await?;
        b.modify(a, 6, 31, 16).await?;
        b.modify(a, 0, 0x14, 0).await?;
        b.modify(a, 0, 0x0b, 0).await?;
        delay.delay_ms(2).await;
        b.program(a, &[[3, 0], [4, 0]]).await?;
    }
    // A share in linear light is a constant offset in logarithmic code.
    let total = (u16::from(level.min(100)) * 255 / 100) as u8;
    let code = |share: u8| {
        let v = f32::from(total) + offsets[share as usize];
        if share == 0 || v < 4.0 {
            0
        } else {
            (v + 0.5) as u8
        }
    };
    let pct = warm.min(100);
    let (mut warm, mut cool) = (code(pct), code(100 - pct));
    if warm == 0 && cool == 0 {
        if pct >= 50 {
            warm = total.max(4);
        } else {
            cool = total.max(4);
        }
    } else if warm == 0 {
        cool = total;
    } else if cool == 0 {
        warm = total;
    }
    b.modify(a, 0, 128, 0).await?;
    delay.delay_ms(2).await;
    b.program(a, &[[3, warm], [4, cool]]).await?;
    b.modify(a, 0, 4, if warm >= 4 { 4 } else { 0 }).await?;
    b.modify(a, 0, 2, if cool >= 4 { 2 } else { 0 }).await
}

pub fn blend(lut: &[u8; 400], step: f32, warm: u8) -> [u8; 4] {
    let step = step.clamp(0., 9.);
    let warmth = f32::from(warm.min(100)) * 9. / 100.;
    let (b, w) = ((step as usize).min(8), (warmth as usize).min(8));
    let (bf, wf) = (step - b as f32, warmth - w as f32);
    let mut values = core::array::from_fn(|field| {
        let at = |i: usize| f32::from(lut[4 * i + field]);
        let row = |i: usize| (1. - bf) * at(i * 10 + b) + bf * at(i * 10 + b + 1);
        ((1. - wf) * row(w) + wf * row(w + 1) + 0.5) as u8
    });
    for (i, enabled) in [warm < 100, warm > 0].into_iter().enumerate() {
        if enabled {
            values[i] = values[i].max(1);
        } else {
            values[i] = 0;
            values[i + 2] = 0;
        }
    }
    values
}

pub async fn picco(
    b: &mut Bus<'_, impl I2c>,
    delay: &mut impl DelayNs,
    init: bool,
    codes: Option<[u8; 4]>,
) -> Option<()> {
    let a = 0x38;
    let Some([cool, warm, cc, wc]) = codes else {
        b.modify(a, 0, 20, 0).await?;
        b.modify(a, 0, 11, 0).await?;
        return b.modify(a, 0, 128, 128).await;
    };
    if init {
        b.modify(a, 0, 128, 0).await?;
        delay.delay_ms(2).await;
        setup(b, a).await?;
    }
    b.program(a, &[[3, cool], [4, warm]]).await?;
    b.modify(a, 5, 31, cc).await?;
    b.modify(a, 6, 31, wc).await?;
    b.modify(a, 0, 20, if cool != 0 { 4 } else { 0 }).await?;
    b.modify(a, 0, 11, if warm != 0 { 2 } else { 0 }).await
}
