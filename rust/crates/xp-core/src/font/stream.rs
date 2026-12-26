//! Independent, byte-bounded range streams for generated two-bit glyphs.
#![forbid(unsafe_code)]

struct Decoder<'a> {
    tail: core::slice::Iter<'a, u8>,
    code: u32,
    range: u32,
}

impl Decoder<'_> {
    // The encoder rounds the final interval and drops the zero suffix.
    #[inline(always)]
    fn bit(&mut self, p: u8) -> bool {
        let cut = (self.range >> 8) * u32::from(p);
        let high = self.code >= cut;
        if high {
            self.code -= cut;
            self.range -= cut;
        } else {
            self.range = cut;
        }
        if self.range < 1 << 24 {
            self.range <<= 8;
            self.code = (self.code << 8) | u32::from(*self.tail.next().unwrap_or(&0));
        }
        high
    }
}

#[inline(never)]
#[optimize(speed)]
pub(super) fn unpack(
    input: &[u8],
    model: &[[u8; 3]; 2304],
    width: u8,
    height: u8,
    dest: &mut [u8],
) -> bool {
    if width > 63
        || height > 63
        || dest.len() != (usize::from(width) * usize::from(height)).div_ceil(4)
    {
        return false;
    }
    let mut tail = input.iter();
    let code = u32::from_be_bytes(core::array::from_fn(|_| *tail.next().unwrap_or(&0)));
    let mut reader = Decoder {
        tail,
        code,
        range: u32::MAX,
    };
    // Per column keep the last pixel and the quantized pixel two rows up.
    // Last column is a permanent zero for the north-east neighbour.
    let mut history = [0u8; 64];
    let mut out = dest.iter_mut();
    let mut packed = 0u8;
    let mut left = 4;
    for _ in 0..height {
        let (mut west, mut far, mut nw) = (0u8, 0, 0);
        for x in 0..usize::from(width) {
            let north = history[x] & 3;
            let near = west | (north << 2) | nw << 4 | history[x + 1] << 6;
            let band = far + (history[x] >> 2);
            let [a, b, c] = model[usize::from(near) + 256 * usize::from(band)];
            let value = if !reader.bit(a) {
                0
            } else if !reader.bit(b) {
                3
            } else if reader.bit(c) {
                1
            } else {
                2
            };
            history[x] = value | (12 * ((north + 1) >> 1));
            (far, west, nw) = ((west + 1) >> 1, value, north);
            packed = (packed << 2) | value;
            left -= 1;
            if left == 0 {
                let Some(next) = out.next() else { return false };
                *next = packed;
                left = 4;
            }
        }
    }
    if let Some(next) = out.next() {
        *next = packed << (2 * left);
    }
    true
}
