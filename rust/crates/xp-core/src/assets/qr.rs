#![forbid(unsafe_code)]
//! ECC-L encoder for the five versions selected by qr_plan.
//! Adapted from ricmoo/QRCode (MIT, Richard Moore 2017). See lib/QRCode/LICENSE.txt.
#![forbid(unsafe_code)]

pub struct Version {
    number: usize,
    raw_bits: usize,
    blocks: usize,
    parity: usize,
}

impl Version {
    pub fn new(version: u8) -> Option<Self> {
        let (raw_bits, blocks, parity) = match version {
            4 => (807, 1, 20),
            10 => (2768, 4, 18),
            20 => (8683, 8, 28),
            30 => (17483, 15, 30),
            40 => (29648, 25, 30),
            _ => return None,
        };
        Some(Self {
            number: version.into(),
            raw_bits,
            blocks,
            parity,
        })
    }

    fn side(&self) -> usize {
        self.number * 4 + 17
    }

    pub fn bitmap(&self) -> usize {
        (self.side() * self.side()).div_ceil(8)
    }

    pub fn scratch(&self) -> usize {
        self.raw_bits.div_ceil(8) * 2 + self.bitmap() + self.parity
    }

    pub fn encode(&self, text: &[u8], bitmap: &mut [u8], scratch: &mut [u8]) -> Option<()> {
        let modules = bitmap.get_mut(..self.bitmap())?;
        let scratch = scratch.get_mut(..self.scratch())?;
        let (reserved, work) = scratch.split_at_mut(self.bitmap());
        let (input, work) = work.split_at_mut(self.raw_bits.div_ceil(8));
        let (words, coefficients) = work.split_at_mut(input.len());
        let capacity = self.raw_bits / 8 - self.blocks * self.parity;
        pack(text, self.number, &mut input[..capacity]);
        interleave(&input[..capacity], self.blocks, words, coefficients);
        modules.fill(0);
        reserved.fill(0);
        let mut grid = Grid {
            modules,
            reserved,
            n: self.side(),
        };
        grid.patterns(self.number);
        grid.place(words);
        grid.choose_mask();
        Some(())
    }
}

fn alpha(c: u8) -> Option<usize> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as usize),
        b'A'..=b'Z' => Some((c - b'A') as usize + 10),
        _ => b" $%*+-./:".iter().position(|&v| v == c).map(|n| 36 + n),
    }
}

fn pack(text: &[u8], version: usize, data: &mut [u8]) {
    data.fill(0);
    let range = usize::from(version > 9) + usize::from(version > 26);
    let mut offset = 0;
    let mut append = |value: usize, bits: usize| {
        for shift in (0..bits).rev() {
            // qr_plan can choose a version too small for byte mode. Only the
            // data prefix enters the legacy parity calculation in that case.
            let Some(byte) = data.get_mut(offset / 8) else {
                return;
            };
            *byte |= (((value >> shift) & 1) as u8) << (7 - offset % 8);
            offset += 1;
        }
    };
    if text.iter().all(u8::is_ascii_digit) {
        append(1, 4);
        append(text.len(), 10 + 2 * range);
        for group in text.chunks(3) {
            append(
                group.iter().fold(0, |v, &c| v * 10 + usize::from(c - b'0')),
                group.len() * 3 + 1,
            );
        }
    } else if text.iter().all(|&c| alpha(c).is_some()) {
        append(2, 4);
        append(text.len(), 9 + 2 * range);
        for group in text.chunks(2) {
            append(
                group
                    .iter()
                    .filter_map(|&c| alpha(c))
                    .fold(0, |v, n| v * 45 + n),
                group.len() * 5 + 1,
            );
        }
    } else {
        append(4, 4);
        append(text.len(), if range == 0 { 8 } else { 16 });
        for &c in text {
            append(c.into(), 8)
        }
    }
    append(0, 4);
    let mut pad = 0xec;
    for byte in &mut data[offset.div_ceil(8)..] {
        *byte = pad;
        pad ^= 0xec ^ 0x11;
    }
}

fn multiply(x: u8, y: u8) -> u8 {
    let mut product = 0u8;
    for i in (0..8).rev() {
        product = (product << 1) ^ ((product >> 7) * 0x1d) ^ (((y >> i) & 1) * x);
    }
    product
}

fn interleave(data: &[u8], blocks: usize, words: &mut [u8], generator: &mut [u8]) {
    generator.fill(0);
    generator[generator.len() - 1] = 1;
    let mut root = 1;
    for _ in 0..generator.len() {
        for i in 0..generator.len() {
            generator[i] =
                multiply(generator[i], root) ^ generator.get(i + 1).copied().unwrap_or(0);
        }
        root = multiply(root, 2);
    }
    words.fill(0);
    let short = data.len() / blocks;
    let first_long = blocks - data.len() % blocks;
    let (payload, parity) = words.split_at_mut(data.len());
    let mut start = 0;
    for block in 0..blocks {
        let count = short + usize::from(block >= first_long);
        for (row, &byte) in data[start..start + count].iter().enumerate() {
            if row < short {
                payload[row * blocks + block] = byte;
            } else {
                payload[short * blocks + block - first_long] = byte;
            }
            let factor = byte ^ parity[block];
            for (i, &coefficient) in generator.iter().enumerate() {
                let index = i * blocks + block;
                parity[index] = parity.get(index + blocks).copied().unwrap_or(0)
                    ^ multiply(coefficient, factor);
            }
        }
        start += count;
    }
}

fn bit(bytes: &[u8], i: usize) -> bool {
    bytes[i / 8] & (128 >> (i % 8)) != 0
}

struct Grid<'a> {
    n: usize,
    modules: &'a mut [u8],
    reserved: &'a mut [u8],
}

impl Grid<'_> {
    fn fixed(&mut self, x: usize, y: usize, on: bool) {
        let i = y * self.n + x;
        let mask = 128 >> (i % 8);
        self.reserved[i / 8] |= mask;
        let byte = &mut self.modules[i / 8];
        *byte = (*byte & !mask) | if on { mask } else { 0 };
    }

    fn target(&mut self, x: usize, y: usize, radius: usize) {
        for row in y.saturating_sub(radius)..=(y + radius).min(self.n - 1) {
            for col in x.saturating_sub(radius)..=(x + radius).min(self.n - 1) {
                let d = row.abs_diff(y).max(col.abs_diff(x));
                self.fixed(
                    col,
                    row,
                    if radius == 4 {
                        d != 2 && d != 4
                    } else {
                        d != 1
                    },
                );
            }
        }
    }

    fn patterns(&mut self, version: usize) {
        let n = self.n;
        for i in 0..n {
            self.fixed(6, i, i % 2 == 0);
            self.fixed(i, 6, i % 2 == 0);
        }
        self.target(3, 3, 4);
        self.target(n - 4, 3, 4);
        self.target(3, n - 4, 4);
        let last = version / 7 + 1;
        let step = (version * 4 + last * 2 + 3) / (2 * last) * 2;
        let position = |i| if i == 0 { 6 } else { n - 7 - (last - i) * step };
        for i in 0..=last {
            for j in 0..=last {
                if (i == 0 && (j == 0 || j == last)) || (j == 0 && i == last) {
                    continue;
                }
                self.target(position(i), position(j), 2);
            }
        }
        self.format(0);
        if version >= 7 {
            let mut rem = version;
            for _ in 0..12 {
                rem = (rem << 1) ^ ((rem >> 11) * 0x1f25);
            }
            let bits = version << 12 | rem;
            for i in 0..18 {
                let a = n - 11 + i % 3;
                let on = bits >> i & 1 != 0;
                self.fixed(a, i / 3, on);
                self.fixed(i / 3, a, on);
            }
        }
    }

    fn format(&mut self, mask: usize) {
        let data = 8 | mask;
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = ((data << 10) | rem) ^ 0x5412;
        for i in 0..15 {
            let on = bits >> i & 1 != 0;
            if i < 8 {
                self.fixed(8, i + usize::from(i >= 6), on);
                self.fixed(self.n - 1 - i, 8, on);
            } else {
                self.fixed(if i == 8 { 7 } else { 14 - i }, 8, on);
                self.fixed(8, self.n - 15 + i, on);
            }
        }
        self.fixed(8, self.n - 8, true);
    }

    fn place(&mut self, words: &[u8]) {
        let mut source = 0;
        let mut up = true;
        for pair in (1..self.n).rev().step_by(2) {
            let right = pair - usize::from(pair <= 6);
            for row in 0..self.n {
                let y = if up { self.n - 1 - row } else { row };
                for x in [right, right - 1] {
                    let i = y * self.n + x;
                    if !bit(self.reserved, i) {
                        if bit(words, source) {
                            self.modules[i / 8] |= 128 >> (i % 8);
                        }
                        source += 1;
                    }
                }
            }
            up = !up;
        }
    }

    fn mask(&mut self, mask: usize) {
        for y in 0..self.n {
            for x in 0..self.n {
                let i = y * self.n + x;
                if bit(self.reserved, i) {
                    continue;
                }
                let invert = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 6 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                if invert {
                    self.modules[i / 8] ^= 128 >> (i % 8);
                }
            }
        }
    }

    fn score(&self) -> usize {
        let mut score = 0;
        let mut black = 0;
        let n = self.n;
        for row in 0..n {
            for (mut index, stride) in [(row * n, 1), (row, n)] {
                let mut window = 0;
                let mut run = 0;
                for column in 0..n {
                    let dark = bit(self.modules, index);
                    run = if (window & 1 != 0) == dark {
                        run + 1
                    } else {
                        1
                    };
                    score += match run {
                        5 => 3,
                        6.. => 1,
                        _ => 0,
                    };
                    window = (window << 1 | usize::from(dark)) & 0x7ff;
                    if column >= 10 && matches!(window, 0x05d | 0x5d0) {
                        score += 40;
                    }
                    if stride == 1 {
                        black += usize::from(dark);
                        if row > 0
                            && column > 0
                            && run >= 2
                            && bit(self.modules, index - n) == dark
                            && bit(self.modules, index - n - 1) == dark
                        {
                            score += 3;
                        }
                    }
                    index += stride;
                }
            }
        }
        let total = n * n;
        score
            + 10 * ((black * 20)
                .abs_diff(total * 10)
                .div_ceil(total)
                .saturating_sub(1))
    }

    fn choose_mask(&mut self) {
        let mut best = (usize::MAX, 0);
        for mask in 0..8 {
            self.format(mask);
            self.mask(mask);
            best = best.min((self.score(), mask));
            self.mask(mask);
        }
        self.format(best.1);
        self.mask(best.1);
    }
}
