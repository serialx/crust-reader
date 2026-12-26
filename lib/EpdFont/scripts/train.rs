// Host encoder for the built-in two-bit faces. stdin is (width, height, tight bytes) per Noto glyph.
// stdout starts with the shared model, then one byte count and stream per glyph.
#![forbid(unsafe_code)]
use std::io::{self, Read, Write};

fn walk<T>(
    mut input: &[u8],
    state: &mut T,
    mut pixel: impl FnMut(&mut T, usize, usize, bool),
    mut finish: impl FnMut(&mut T),
) {
    while !input.is_empty() {
        let (w, h) = (usize::from(input[0]), usize::from(input[1]));
        let len = (w * h).div_ceil(4);
        let data = &input[2..2 + len];
        input = &input[2 + len..];
        let get = |x: isize, y: isize| {
            if x < 0 || x >= w as isize || y < 0 {
                return 0;
            }
            let i = y as usize * w + x as usize;
            usize::from((data[i / 4] >> (6 - 2 * (i % 4))) & 3)
        };
        let q = [0, 1, 1, 2];
        for y in 0..h as isize {
            for x in 0..w as isize {
                let near = get(x - 1, y)
                    + 4 * get(x, y - 1)
                    + 16 * get(x - 1, y - 1)
                    + 64 * get(x + 1, y - 1);
                let context = near + 256 * (q[get(x - 2, y)] + 3 * q[get(x, y - 2)]);
                let value = get(x, y);
                pixel(state, context, 0, value != 0);
                if value != 0 {
                    pixel(state, context, 1, value != 3);
                    if value != 3 {
                        pixel(state, context, 2, value == 1);
                    }
                }
            }
        }
        finish(state);
    }
}

struct Encoder {
    low: u64,
    range: u32,
    bytes: Vec<u8>,
}
impl Encoder {
    fn new() -> Self {
        Self {
            low: 0,
            range: u32::MAX,
            bytes: vec![0],
        }
    }
    fn shift(&mut self) {
        if self.low >> 32 != 0 {
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
        self.bytes.push((self.low >> 24) as u8);
        self.low = (self.low & 0xffffff) << 8;
    }
    fn bit(&mut self, p: u8, one: bool) {
        let bound = (self.range >> 8) * u32::from(p);
        if one {
            self.low += u64::from(bound);
            self.range -= bound;
        } else {
            self.range = bound;
        }
        if self.range < 1 << 24 {
            self.range <<= 8;
            self.shift();
        }
    }
    fn finish(&mut self, output: &mut Vec<u8>) {
        // A decoder reads zero after the end. Pick the shortest such prefix
        // inside the final interval and propagate any carry into earlier bytes.
        for bits in [32, 24, 16, 8] {
            let mask = (1u64 << bits) - 1;
            let rounded = (self.low + mask) & !mask;
            if rounded - self.low < u64::from(self.range) {
                self.low = rounded;
                break;
            }
        }
        for _ in 0..4 {
            self.shift();
        }
        assert_eq!(self.bytes[0], 0);
        while self.bytes.len() > 1 && self.bytes.last() == Some(&0) {
            self.bytes.pop();
        }
        output.push(u8::try_from(self.bytes.len() - 1).unwrap());
        output.extend_from_slice(&self.bytes[1..]);
        *self = Self::new();
    }
}
fn main() -> io::Result<()> {
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let mut counts = vec![[0u64; 2]; 2304 * 3];
    walk(
        &input,
        &mut counts,
        |counts, c, j, b| counts[c * 3 + j][usize::from(b)] += 1,
        |_| {},
    );
    let model: Vec<u8> = counts
        .iter()
        .map(|[z, o]| {
            let total = 5 * (z + o) + 4;
            (((5 * z + 2) * 256 + total / 2) / total).clamp(1, 255) as u8
        })
        .collect();
    let mut out = model.clone();
    let mut coder = Encoder::new();
    walk(
        &input,
        &mut coder,
        |coder, c, j, b| coder.bit(model[3 * c + j], b),
        |coder| coder.finish(&mut out),
    );
    io::stdout().write_all(&out)
}
