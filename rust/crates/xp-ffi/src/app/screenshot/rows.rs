#![forbid(unsafe_code)]

pub(super) const BAND: usize = 80;

pub(super) struct Rows<'a> {
    pub strip: &'a mut [u8],
    pub width: usize,
    pub height: usize,
    pub orientation: u8,
    pub cached: Option<usize>,
}

impl Rows<'_> {
    pub fn pack(
        &mut self,
        first: usize,
        stride: usize,
        out: &mut [u8],
        mut paint: impl FnMut(&mut [u8], usize, usize) -> bool,
    ) -> bool {
        out.fill(0);
        let pitch = self.width / 8;
        if matches!(self.orientation, 0 | 2) {
            let inverted = self.orientation == 2;
            let count = out.len() / stride;
            let left = if inverted {
                first
            } else {
                self.width - first - count
            };
            for top in (0..self.height).step_by(BAND) {
                let n = BAND.min(self.height - top);
                if !paint(self.strip, top, n) {
                    return false;
                }
                for y in (0..n).step_by(8) {
                    let byte = if inverted {
                        (top + y) / 8
                    } else {
                        (self.height - top - y - 8) / 8
                    };
                    for b in left / 8..(left + count).div_ceil(8) {
                        let mut block = 0u64;
                        for k in 0..8 {
                            let row = y + if inverted { k } else { 7 - k };
                            block = (block << 8) | u64::from(self.strip[row * pitch + b]);
                        }
                        for (bit, v) in transpose(block).into_iter().enumerate() {
                            let x = (b * 8 + bit).wrapping_sub(left);
                            if x < count {
                                let row = if inverted { x } else { count - 1 - x };
                                out[row * stride + byte] = v;
                            }
                        }
                    }
                }
            }
        } else {
            // A file chunk can straddle two whole bands. Keep the second for the next chunk.
            let cw = self.orientation == 1;
            for (i, dst) in out.chunks_exact_mut(stride).enumerate() {
                let y = if cw {
                    first + i
                } else {
                    self.height - 1 - first - i
                };
                let top = y / BAND * BAND;
                if self.cached != Some(top) {
                    if !paint(self.strip, top, BAND.min(self.height - top)) {
                        return false;
                    }
                    self.cached = Some(top);
                }
                let start = (y - top) * pitch;
                let src = &self.strip[start..start + pitch];
                if cw {
                    for (d, v) in dst.iter_mut().zip(src.iter().rev()) {
                        *d = v.reverse_bits();
                    }
                } else {
                    dst[..pitch].copy_from_slice(src);
                }
            }
        }
        true
    }
}

// Exchange 1-, 2- and 4-bit blocks across the diagonal of an 8x8 tile.
fn transpose(mut x: u64) -> [u8; 8] {
    let t = (x ^ (x >> 7)) & 0x00aa00aa00aa00aa;
    x ^= t ^ (t << 7);
    let t = (x ^ (x >> 14)) & 0x0000cccc0000cccc;
    x ^= t ^ (t << 14);
    let t = (x ^ (x >> 28)) & 0x00000000f0f0f0f0;
    (x ^ t ^ (t << 28)).to_be_bytes()
}
