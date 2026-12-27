#![forbid(unsafe_code)]
//! X4 source rows and controller padding stay in one chip-select interval.
use super::{Config, Image, Pixels};
use crate::{constants::INVALID, Bus};

const STRIDE: usize = 100;
const HEIGHT: usize = 480;
const ROWS: usize = 80;

pub struct Bands<'a, F> {
    pub scratch: &'a mut [u8],
    pub prepared: bool,
    pub paint: F,
}

impl<F: FnMut(Option<u8>, &mut [u8], u16, u16) -> Result<(), u32>> Bands<'_, F> {
    fn render(
        &mut self,
        pixels: Pixels,
        y: usize,
        rows: usize,
        combined: bool,
    ) -> Result<u32, u32> {
        if self.prepared && combined {
            // The source already composed these bytes, retaining the page
            // under clear pixels. Only the first physical band carries the
            // population of the relative high mask in the unused half.
            (self.paint)(None, self.scratch, y as u16, rows as u16)?;
            return Ok(if y == 0 && pixels == Pixels::MsbOverBase {
                u32::from_ne_bytes(self.scratch[4000..4004].try_into().unwrap())
            } else {
                0
            });
        }
        let (out, other) = self.scratch.split_at_mut(rows * STRIDE);
        let mut paint = |plane, dest: &mut [u8]| (self.paint)(plane, dest, y as u16, rows as u16);
        if !combined {
            let plane = match pixels {
                Pixels::Base => Some(0),
                Pixels::Lsb => Some(1),
                Pixels::Msb => Some(2),
                _ => None,
            };
            paint(plane, out)?;
            return Ok(if pixels == Pixels::Msb {
                out.iter().map(|b| b.count_ones()).sum()
            } else {
                0
            });
        }
        let mask = &mut other[..out.len()];
        paint(Some(0), out)?;
        paint(Some(1), mask)?;
        for (dst, lsb) in out.iter_mut().zip(&*mask) {
            *dst |= lsb;
        }
        if pixels == Pixels::LsbOverBase {
            return Ok(0);
        }
        paint(Some(2), mask)?;
        let mut ones = 0;
        for (dst, msb) in out.iter_mut().zip(&*mask) {
            ones += msb.count_ones();
            if pixels == Pixels::GrayBaseline {
                *dst &= !msb;
            } else {
                *dst ^= msb;
            }
        }
        Ok(ones)
    }
}

impl<F: FnMut(Option<u8>, &mut [u8], u16, u16) -> Result<(), u32>> Image for Bands<'_, F> {
    fn resident(&self) -> bool {
        true
    }
    fn bytes(&self) -> &[u8] {
        &[]
    }
    fn send(
        &mut self,
        bus: &mut impl Bus,
        cmd: u8,
        config: &Config,
        pixels: Pixels,
        invert: bool,
    ) -> Result<u32, u32> {
        if self.scratch.len() < ROWS * STRIDE {
            return Err(INVALID);
        }
        let combined = matches!(
            pixels,
            Pixels::LsbOverBase | Pixels::MsbOverBase | Pixels::GrayBaseline
        );
        let rows = if combined { ROWS / 2 } else { ROWS };
        let white = [0xff; STRIDE];
        let mut ones = 0;
        for offset in (0..HEIGHT).step_by(rows) {
            let y = if config.row_reverse != 0 {
                HEIGHT - offset - rows
            } else {
                offset
            };
            match self.render(pixels, y, rows, combined) {
                Ok(count) => ones += count,
                Err(status) => {
                    if offset != 0 {
                        bus.txn_end();
                    }
                    return Err(status);
                }
            }
            if offset == 0 {
                bus.cmd(cmd);
                bus.txn_begin();
                for _ in 0..config.gate_offset {
                    bus.txn_write(&white);
                }
            }
            let data = &mut self.scratch[..rows * STRIDE];
            if config.row_reverse != 0 {
                for i in 0..rows / 2 {
                    let j = rows - 1 - i;
                    let (left, right) = data.split_at_mut(j * STRIDE);
                    left[i * STRIDE..(i + 1) * STRIDE].swap_with_slice(&mut right[..STRIDE]);
                }
            }
            if config.mirror != 0 {
                for row in data.chunks_exact_mut(STRIDE) {
                    row.reverse();
                    for byte in row {
                        *byte = byte.reverse_bits();
                    }
                }
            }
            if invert {
                for byte in &mut *data {
                    *byte = !*byte;
                }
            }
            bus.txn_write(data);
        }
        for _ in config.gate_offset + HEIGHT as u16..config.controller_height {
            bus.txn_write(&white);
        }
        bus.txn_end();
        Ok(ones)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_gray_replays_the_base_and_counts_the_original_msb() {
        let mut scratch = [0u8; ROWS * STRIDE];
        let mut source = Bands {
            prepared: false,
            scratch: &mut scratch,
            paint: |plane, dest: &mut [u8], y, rows| {
                assert_eq!((y, rows), (40, 40));
                dest.fill(match plane {
                    Some(0) => 0b0011_0001,
                    Some(1) => 0b0101_0110,
                    Some(2) => 0b0100_1101,
                    _ => return Err(INVALID),
                });
                Ok(())
            },
        };
        for (plane, expected, ones) in [
            (Pixels::LsbOverBase, 0b0111_0111, 0),
            (Pixels::MsbOverBase, 0b0011_1010, 16_000),
            (Pixels::GrayBaseline, 0b0011_0010, 16_000),
        ] {
            assert_eq!(source.render(plane, 40, 40, true), Ok(ones));
            assert!(source.scratch[..4000].iter().all(|&b| b == expected));
        }
    }
}
