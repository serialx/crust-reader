#![forbid(unsafe_code)]
//! Project a resident EPUB pixel cache into a native display strip.
use super::frame::{Target, MODE_DITHER_BW};

// Bit k in each selector includes cache level k. Dithering alternates selectors by logical column.
const fn table(even: u8, odd: u8) -> [u32; 256] {
    let mut values = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut i = 0;
        while i < 4 {
            let level = (byte >> (6 - 2 * i)) & 3;
            let levels = if i & 1 == 0 { even } else { odd };
            values[byte] |= (((levels >> level) & 1) as u32) << (8 * i);
            i += 1;
        }
        byte += 1;
    }
    values
}

static BLACK: [u32; 256] = table(7, 7);
static DIFF_LSB: [u32; 256] = table(2, 2);
static DIFF_MSB: [u32; 256] = table(6, 6);
static ABS_LSB_WHITE: [u32; 256] = table(10, 10);
static ABS_MSB_WHITE: [u32; 256] = table(12, 12);
static DITHER: [[u32; 256]; 4] = [table(7, 3), table(3, 7), table(1, 3), table(3, 1)];

#[derive(Clone, Copy)]
enum Write {
    Set,
    Clear,
    Replace,
}
impl Write {
    #[inline(always)]
    #[optimize(speed)]
    fn apply(self, byte: &mut u8, bits: u8, mask: u8) {
        match self {
            Self::Set => *byte |= bits & mask,
            Self::Clear => *byte &= !(bits & mask),
            Self::Replace => *byte = (*byte & !mask) | (bits & mask),
        }
    }
}

struct Source<'a> {
    data: &'a [u8],
    stride: usize,
    tables: [&'static [u32; 256]; 2],
    mono: bool,
    invert: u8,
}
impl Source<'_> {
    #[inline(always)]
    fn four(&self, row: usize, group: usize) -> u8 {
        let base = row * self.stride;
        if self.mono {
            let byte = self.data[base + group / 2];
            ((byte ^ self.invert) >> (4 - (group & 1) * 4)) & 15
        } else {
            // Collect the low bit of each byte lane into an MSB-first nibble.
            (self.tables[row & 1][self.data[base + group] as usize].wrapping_mul(0x0804_0201) >> 24)
                as u8
                & 15
        }
    }
}

// Expand four bits into separate byte lanes to transpose up to eight cache rows at once.
const fn lanes(n: u32) -> u32 {
    ((n & 8) >> 3) | ((n & 4) << 6) | ((n & 2) << 15) | ((n & 1) << 24)
}
const LANES: [u32; 16] = {
    let mut a = [0; 16];
    let mut i = 0;
    while i < 16 {
        a[i] = lanes(i as u32);
        i += 1;
    }
    a
};

struct Band<'a> {
    bytes: &'a mut [u8],
    first: usize,
    pitch: usize,
    width: usize,
    height: usize,
    op: Write,
}

impl Band<'_> {
    #[inline(always)]
    #[optimize(speed)]
    fn portrait<const REVERSE: bool>(
        &mut self,
        src: &Source<'_>,
        x: usize,
        y: usize,
        h: usize,
        columns: core::ops::Range<usize>,
    ) {
        let left = columns.start;
        let right = columns.end;
        let mut row = 0;
        while row < h {
            let px = if REVERSE {
                y + row
            } else {
                self.width - 1 - y - row
            };
            let offset = if REVERSE { px & 7 } else { 7 - (px & 7) };
            let count = (8 - offset).min(h - row);
            let shift = 8 - offset - count;
            let mask = (((1u16 << count) - 1) << shift) as u8;
            // Accumulate neighboring tiles together so each pass reads consecutive cache bytes.
            let groups = right.div_ceil(4);
            for first_group in (left / 4..groups).step_by(16) {
                let end_group = (first_group + 16).min(groups);
                let mut tiles = [0u32; 16];
                let active = &mut tiles[..end_group - first_group];
                for r in row..row + count {
                    if src.mono {
                        for (offset, tile) in active.iter_mut().enumerate() {
                            *tile =
                                (*tile << 1) | LANES[src.four(r, first_group + offset) as usize];
                        }
                    } else {
                        let base = r * src.stride;
                        let packed = &src.data[base + first_group..base + end_group];
                        let table = src.tables[r & 1];
                        for (tile, &byte) in active.iter_mut().zip(packed) {
                            *tile = (*tile << 1) | table[byte as usize];
                        }
                    }
                }
                for (offset, &tile) in active.iter().enumerate() {
                    if tile == 0 && !matches!(self.op, Write::Replace) {
                        continue;
                    }
                    let group = first_group + offset;
                    let a = (group * 4).max(left);
                    let b = (group * 4 + 4).min(right);
                    let bits = tile << shift;
                    // Walk destination rows in increasing address order for both rotations.
                    let (sy, mut lanes, mask) = if REVERSE {
                        (
                            self.height - x - b,
                            bits.swap_bytes() >> ((group * 4 + 4 - b) * 8),
                            mask,
                        )
                    } else {
                        (
                            x + a,
                            bits.reverse_bits().swap_bytes() >> ((a & 3) * 8),
                            mask.reverse_bits(),
                        )
                    };
                    let mut dest = (sy - self.first) * self.pitch + px / 8;
                    for _ in a..b {
                        self.op.apply(&mut self.bytes[dest], lanes as u8, mask);
                        lanes >>= 8;
                        dest += self.pitch;
                    }
                }
            }
            row += count;
        }
    }
    fn landscape<const REVERSE: bool>(
        &mut self,
        src: &Source<'_>,
        x: usize,
        y: usize,
        w: usize,
        rows: core::ops::Range<usize>,
    ) {
        for r in rows {
            let sy = if REVERSE {
                self.height - 1 - y - r
            } else {
                y + r
            };
            let dest =
                &mut self.bytes[(sy - self.first) * self.pitch..(sy - self.first + 1) * self.pitch];
            let mut col = 0;
            let native_edge = if REVERSE { self.width - x } else { x };
            if !src.mono && native_edge & 7 == 0 {
                let table = src.tables[r & 1];
                let base = r * src.stride;
                // The multiplier gathers four one-bit lanes in native bit order.
                let factor = if REVERSE { 0x0102_0408 } else { 0x0804_0201 };
                let four = |b: u8| (table[b as usize].wrapping_mul(factor) >> 24) as u8 & 15;
                for (i, pair) in src.data[base..base + (w / 8) * 2]
                    .chunks_exact(2)
                    .enumerate()
                {
                    let (a, b) = (four(pair[0]), four(pair[1]));
                    let (index, bits) = if REVERSE {
                        (native_edge / 8 - 1 - i, a | b << 4)
                    } else {
                        (native_edge / 8 + i, a << 4 | b)
                    };
                    self.op.apply(&mut dest[index], bits, 255);
                }
                col = w / 8 * 8;
            }
            while col < w {
                let px = if REVERSE {
                    self.width - 1 - x - col
                } else {
                    x + col
                };
                let offset = if REVERSE { 7 - (px & 7) } else { px & 7 };
                let count = (8 - offset).min(w - col);
                let mut bits = 0u8;
                let mut used = 0;
                while used < count {
                    let pos = col + used;
                    let take = (4 - (pos & 3)).min(count - used);
                    let four = src.four(r, pos / 4);
                    bits = (bits << take) | ((four >> (4 - (pos & 3) - take)) & ((1 << take) - 1));
                    used += take;
                }
                let shift = 8 - offset - count;
                let mask = (((1u16 << count) - 1) << shift) as u8;
                bits <<= shift;
                if REVERSE {
                    self.op
                        .apply(&mut dest[px / 8], bits.reverse_bits(), mask.reverse_bits())
                } else {
                    self.op.apply(&mut dest[px / 8], bits, mask)
                }
                col += count;
            }
        }
    }
}

/// Transpose four covered columns into four native bytes on a validated portrait band.
pub fn covered_portrait(
    t: &Target,
    out: &mut [u8],
    y: usize,
    w: usize,
    h: usize,
    columns: core::ops::Range<usize>,
    data: &[u8],
    coverage: &[u8],
) {
    let (tables, invert, replace) = match t.mode {
        0 => ([&BLACK; 2], u32::MAX, true),
        MODE_DITHER_BW => ([&DITHER[0], &DITHER[2]], u32::MAX, true),
        1 if t.absolute != 0 => ([&ABS_LSB_WHITE; 2], 0, true),
        2 if t.absolute != 0 => ([&ABS_MSB_WHITE; 2], 0, true),
        1 => ([&DIFF_LSB; 2], 0, false),
        2 => ([&DIFF_MSB; 2], 0, false),
        _ => return,
    };
    let stride = w.div_ceil(4);
    let mask_stride = w.div_ceil(8);
    let mut row = 0;
    while row < h {
        let pos = if t.orientation == 0 {
            y + row
        } else {
            t.width as usize - 1 - y - row
        };
        let off = if t.orientation == 0 {
            pos & 7
        } else {
            7 - (pos & 7)
        };
        let n = (8 - off).min(h - row);
        // Skip transparent 32-column tiles before touching the packed colors.
        for first in (columns.start / 32..columns.end.div_ceil(32)).map(|i| i * 32) {
            let mask_start = first / 8;
            if mask_start + 4 <= mask_stride
                && (row..row + n).all(|r| {
                    let at = r * mask_stride + mask_start;
                    coverage[at..at + 4] == [0; 4]
                })
            {
                continue;
            }
            for g in columns.start.max(first) / 4..columns.end.min(first + 32).div_ceil(4) {
                let shift = 4 - 4 * (g & 1);
                let mut bits = 0u32;
                let mut mask = 0u32;
                for r in row..row + n {
                    let m = (coverage[r * mask_stride + g / 2] >> shift) & 15;
                    mask = (mask << 1) | LANES[m as usize];
                    bits = (bits << 1) | tables[(y + r) & 1][data[r * stride + g] as usize];
                }
                if mask == 0 {
                    continue;
                }
                bits ^= invert;
                if !replace {
                    mask &= bits;
                }
                bits &= mask;
                mask <<= 8 - off - n;
                bits <<= 8 - off - n;
                if t.orientation == 2 {
                    mask = mask.reverse_bits().swap_bytes();
                    bits = bits.reverse_bits().swap_bytes();
                }
                for x in (4 * g).max(columns.start)..(4 * g + 4).min(columns.end) {
                    let sy = if t.orientation == 0 {
                        t.height as usize - 1 - x
                    } else {
                        x
                    };
                    let dest = &mut out[(sy - t.origin as usize) * t.stride as usize + pos / 8];
                    let shift = 8 * (x & 3);
                    *dest = (*dest & !((mask >> shift) as u8)) | ((bits >> shift) as u8);
                }
            }
        }
        row += n;
    }
}

/// Four logical pixels as an MSB-first nibble for a plane or thumbnail.
pub fn selected_nibble(byte: u8, mode: u8, absolute: bool, x: i32, y: i32) -> u8 {
    let table = match mode {
        1 if absolute => &ABS_LSB_WHITE,
        2 if absolute => &ABS_MSB_WHITE,
        1 => &DIFF_LSB,
        2 => &DIFF_MSB,
        MODE_DITHER_BW => &DITHER[((y as usize & 1) << 1) | (x as usize & 1)],
        _ => &BLACK,
    };
    (table[byte as usize].wrapping_mul(0x0804_0201) >> 24) as u8 & 15
}

/// Convert a two-bit cache row to the one-bit overlay source, with zero padding.
pub fn pack_monochrome(
    source: &[u8],
    output: &mut [u8],
    x: i32,
    y: i32,
    width: usize,
    dither: bool,
) {
    let table = if dither {
        &DITHER[((y as usize & 1) << 1) | (x as usize & 1)]
    } else {
        &BLACK
    };
    let nibble = |b: u8| (table[b as usize].wrapping_mul(0x0804_0201) >> 24) as u8 & 15;
    for (dest, pair) in output.iter_mut().zip(source.chunks(2)) {
        *dest = (nibble(pair[0]) << 4) | pair.get(1).map_or(0, |&b| nibble(b));
    }
    if width & 7 != 0 {
        if let Some(last) = output.last_mut() {
            *last &= 0xff << (8 - (width & 7));
        }
    }
}

/// Convert a part of a cache row that starts at cache byte `column` of the row.
///
/// `output` is the whole row. The parts of a row must arrive in order, because
/// two cache bytes share an output byte and the second one is added to the first.
pub fn pack_monochrome_run(
    mut source: &[u8],
    output: &mut [u8],
    column: usize,
    (x, y): (i32, i32),
    width: usize,
    dither: bool,
) {
    let mut at = column / 2;
    if column % 2 != 0 {
        let Some((&first, rest)) = source.split_first() else {
            return;
        };
        let mut half = [0];
        // White leaves the high half empty.
        pack_monochrome(
            &[0xff, first],
            &mut half,
            x,
            y,
            (width - at * 8).min(8),
            dither,
        );
        output[at] |= half[0];
        at += 1;
        source = rest;
    }
    if !source.is_empty() {
        let bytes = source.len().div_ceil(2);
        let width = (width - at * 8).min(bytes * 8);
        pack_monochrome(source, &mut output[at..at + bytes], x, y, width, dither);
    }
}

/// A one-bit image can encode either ink or white paper in its set bits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Levels,
    Ink,
    Paper,
}

/// Logical coordinates covered by a valid, unwrapped native band.
pub fn band_range(
    t: &Target,
    len: usize,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> Option<core::ops::Range<usize>> {
    let (lw, lh) = if t.orientation & 1 == 0 {
        (t.height, t.width)
    } else {
        (t.width, t.height)
    };
    if t.orientation > 3
        || t.origin < 0
        || t.rows < 0
        || !(1..=65535).contains(&t.width)
        || !(1..=65535).contains(&t.height)
        || x.saturating_add(width) > lw as usize
        || y.saturating_add(height) > lh as usize
        || t.origin > t.height - t.rows
        || t.stride < (t.width + 7) / 8
        || (t.stride as usize).saturating_mul(t.rows as usize) > len.min(65536)
    {
        return None;
    }
    let first = if t.orientation < 2 {
        t.height - t.origin - t.rows
    } else {
        t.origin
    } as usize;
    Some(first..first + t.rows as usize)
}

/// Returns false before writing when the placement needs the scalar writer's clipping or 16-bit offset wrap.
#[optimize(speed)]
pub fn paint<B: AsRef<[u8]>>(
    t: &Target,
    out: &mut [u8],
    chunks: &[B],
    x: usize,
    y: usize,
    w: usize,
    packing: Packing,
) -> bool {
    let mono = packing != Packing::Levels;
    if w == 0 || w > u16::MAX as usize {
        return false;
    }
    let stride = w.div_ceil(if mono { 8 } else { 4 });
    let vertical = t.orientation & 1 == 0;
    let mut height = 0usize;
    for chunk in chunks {
        let len = chunk.as_ref().len();
        if !len.is_multiple_of(stride) {
            return false;
        }
        height = height.saturating_add(len / stride);
    }
    let Some(clip) = band_range(t, out.len(), x, y, w, height) else {
        return false;
    };
    if t.mode > MODE_DITHER_BW {
        return true;
    }
    let (tables, op) = if mono {
        if matches!(t.mode, 1 | 2) && t.absolute == 0 {
            return true;
        }
        ([&BLACK; 2], Write::Clear)
    } else {
        match t.mode {
            0 => ([&BLACK; 2], Write::Clear),
            1 if t.absolute != 0 => ([&ABS_LSB_WHITE; 2], Write::Replace),
            2 if t.absolute != 0 => ([&ABS_MSB_WHITE; 2], Write::Replace),
            1 => ([&DIFF_LSB; 2], Write::Set),
            2 => ([&DIFF_MSB; 2], Write::Set),
            MODE_DITHER_BW => {
                let phase = x & 1;
                ([&DITHER[phase], &DITHER[phase ^ 2]], Write::Clear)
            }
            _ => return true,
        }
    };
    let first = t.origin as usize;
    let (lo, hi) = (clip.start, clip.end);
    let mut band = Band {
        bytes: out,
        first,
        pitch: t.stride as usize,
        width: t.width as usize,
        height: t.height as usize,
        op,
    };
    let left = lo.saturating_sub(x).min(w);
    let right = hi.saturating_sub(x).min(w);
    if vertical && left == right {
        return true;
    }
    let mut next_y = y;
    for chunk in chunks {
        let data = chunk.as_ref();
        let y = next_y;
        let h = data.len() / stride;
        next_y += h;
        let tabs = [tables[y & 1], tables[(y & 1) ^ 1]];
        let src = Source {
            data,
            stride,
            tables: tabs,
            mono,
            invert: if packing == Packing::Paper { 255 } else { 0 },
        };
        match t.orientation {
            0 => band.portrait::<true>(&src, x, y, h, left..right),
            2 => band.portrait::<false>(&src, x, y, h, left..right),
            1 => band.landscape::<true>(
                &src,
                x,
                y,
                w,
                lo.saturating_sub(y).min(h)..hi.saturating_sub(y).min(h),
            ),
            _ => band.landscape::<false>(
                &src,
                x,
                y,
                w,
                lo.saturating_sub(y).min(h)..hi.saturating_sub(y).min(h),
            ),
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::frame::BorrowedWriter;

    #[test]
    fn monochrome_rows_match_scalar() {
        for width in 1usize..=17 {
            for byte in 0..=255u8 {
                let source = [byte, !byte, byte.reverse_bits(), !byte.reverse_bits(), byte];
                for x in 0..2 {
                    for y in 0..2 {
                        for dither in [false, true] {
                            let mut expected = [0u8; 3];
                            let mut actual = [0u8; 3];
                            for col in 0..width {
                                let level = (source[col / 4] >> (6 - 2 * (col & 3))) & 3;
                                let threshold = [0, 2, 3, 1][(y & 1) * 2 + ((x + col) & 1)];
                                let ink = if dither {
                                    level == 0
                                        || (level == 1 && threshold < 3)
                                        || (level == 2 && threshold == 0)
                                } else {
                                    level < 3
                                };
                                if ink {
                                    expected[col / 8] |= 128 >> (col & 7);
                                }
                            }
                            pack_monochrome(
                                &source[..width.div_ceil(4)],
                                &mut actual[..width.div_ceil(8)],
                                x as i32,
                                y as i32,
                                width,
                                dither,
                            );
                            assert_eq!(expected, actual);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_split_row_equals_the_whole_row() {
        let source = core::array::from_fn::<_, 9, _>(|i| (i * 147 + 31) as u8);
        for width in 1usize..=33 {
            let source = &source[..width.div_ceil(4)];
            for case in 0..8 {
                let (x, y, dither) = (case & 1, case >> 1 & 1, case & 4 != 0);
                let mut whole = [0u8; 5];
                let whole = &mut whole[..width.div_ceil(8)];
                pack_monochrome(source, whole, x, y, width, dither);
                // Each set bit ends a part before that cache byte.
                for cuts in 0..1u32 << (source.len() - 1) {
                    let mut parts = [0u8; 5];
                    let parts = &mut parts[..whole.len()];
                    let mut start = 0;
                    for end in 1..=source.len() {
                        if end == source.len() || cuts >> (end - 1) & 1 != 0 {
                            let run = &source[start..end];
                            pack_monochrome_run(run, parts, start, (x, y), width, dither);
                            start = end;
                        }
                    }
                    assert_eq!(parts, whole, "width={width} case={case} cuts={cuts:b}");
                }
            }
        }
    }

    #[test]
    fn packed_chunks_match_individual_writes() {
        let source = core::array::from_fn::<_, 120, _>(|i| (i * 147 + 31) as u8);
        for orientation in 0..4 {
            for mode in 0..=4 {
                for absolute in 0..2 {
                    for mono in [false, true] {
                        for origin in [0, 3, 9, 15, 23] {
                            for x in 0..8 {
                                let y = 7 - x;
                                let width = 17 - x;
                                let rows = 13;
                                let stride = (width as usize).div_ceil(if mono { 8 } else { 4 });
                                let data = &source[..stride * rows];
                                let mut expected = [0xa6; 40];
                                let t = Target {
                                    data: core::ptr::null_mut(),
                                    len: 40,
                                    stride: 5,
                                    origin,
                                    rows: 8,
                                    width: 35,
                                    height: 32,
                                    mode,
                                    orientation,
                                    absolute,
                                };
                                let mut actual = expected;
                                assert!(paint(
                                    &t,
                                    &mut actual,
                                    &[&data[..stride * 5], &data[stride * 5..]],
                                    x,
                                    y,
                                    width,
                                    if mono { Packing::Ink } else { Packing::Levels }
                                ));
                                let mut writer = BorrowedWriter::new(t, &mut expected);
                                for (dy, row) in data.chunks_exact(stride).enumerate() {
                                    writer.begin_row((y + dy) as i32);
                                    for col in 0..width {
                                        if mono {
                                            if row[col / 8] & (128 >> (col & 7)) != 0 {
                                                writer.pixel((x + col) as i32, 0, false);
                                            }
                                        } else {
                                            writer.pixel(
                                                (x + col) as i32,
                                                (row[col / 4] >> (6 - (col & 3) * 2)) & 3,
                                                false,
                                            );
                                        }
                                    }
                                }
                                assert_eq!(actual,expected,"orientation={orientation} mode={mode} absolute={absolute} mono={mono} x={x} origin={origin}");
                            }
                        }
                    }
                }
            }
        }
    }
}
