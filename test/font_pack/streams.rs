// Independent reader of the proposed on-flash planes.
#![forbid(unsafe_code)]
use std::io::{Cursor, Read};

pub fn take<const N: usize>(src: &mut Cursor<&[u8]>) -> [u8; N] {
    let mut bytes = [0; N];
    src.read_exact(&mut bytes).unwrap();
    bytes
}

struct Decoder<'a> {
    code: u32,
    range: u32,
    tail: std::iter::Chain<std::iter::Copied<std::slice::Iter<'a, u8>>, std::iter::Repeat<u8>>,
}

impl Decoder<'_> {
    fn bit(&mut self, p: u8) -> bool {
        let cut = (self.range >> 8) * u32::from(p);
        let one = self.code >= cut;
        if one {
            self.code -= cut;
            self.range -= cut;
        } else {
            self.range = cut;
        }
        if self.range < 1 << 24 {
            self.range <<= 8;
            self.code = (self.code << 8) | u32::from(self.tail.next().unwrap());
        }
        one
    }
}

fn decode(bytes: &[u8], model: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut tail = bytes.iter().copied().chain(std::iter::repeat(0));
    let mut decoder = Decoder {
        code: u32::from_be_bytes(std::array::from_fn(|_| tail.next().unwrap())),
        range: u32::MAX,
        tail,
    };
    let mut out = vec![0u8; (w * h).div_ceil(4)];
    let (mut prev, mut cur) = ([0usize; 64], [0usize; 64]);
    let q = [0, 1, 1, 2];
    for y in 0..h {
        let (mut west, mut ww, mut nw) = (0, 0, 0);
        for x in 0..w {
            let north = prev[x];
            let idx = west + 4 * north + 16 * nw + 64 * prev[x + 1] + 256 * (q[ww] + 3 * q[cur[x]]);
            let p = &model[3 * idx..];
            let value = if !decoder.bit(p[0]) {
                0
            } else if !decoder.bit(p[1]) {
                3
            } else if decoder.bit(p[2]) {
                1
            } else {
                2
            };
            cur[x] = value;
            (ww, west, nw) = (west, value, north);
            let i = w * y + x;
            out[i / 4] |= (value as u8) << (6 - 2 * (i % 4));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    out
}

pub struct Plane {
    words: Vec<u32>,
    offsets: Vec<u16>,
    lengths: Vec<u8>,
    pub data: Vec<u8>,
}

impl Plane {
    pub fn read(src: &mut Cursor<&[u8]>, noto: bool) -> Self {
        let n = u32::from_le_bytes(take(src)) as usize;
        let words = (0..n).map(|_| u32::from_le_bytes(take(src))).collect();
        let count = if noto { n.div_ceil(16) } else { n };
        let offsets = (0..count).map(|_| u16::from_le_bytes(take(src))).collect();
        let mut lengths = vec![0; if noto { n } else { 0 }];
        src.read_exact(&mut lengths).unwrap();
        let mut data = vec![0; u16::from_le_bytes(take(src)) as usize];
        src.read_exact(&mut data).unwrap();
        Self {
            words,
            offsets,
            lengths,
            data,
        }
    }
    pub fn len(&self) -> usize {
        self.words.len()
    }
    pub fn offset(&self, i: usize) -> usize {
        if self.lengths.is_empty() {
            return self.offsets[i] as usize;
        }
        self.offsets[i / 16] as usize
            + self.lengths[i & !15..i]
                .iter()
                .map(|x| *x as usize)
                .sum::<usize>()
    }
    pub fn check(&self, i: usize, pairs: &[u8], model: &[u8], record: &[u8], expected: &[u8]) {
        let v = self.words[i];
        let (w, h) = (v & 63, (v >> 6) & 63);
        let xy = (v >> 22) as usize * 2;
        assert_eq!([w as u8, h as u8], record[..2]);
        assert_eq!(
            ((v >> 12) & 1023) as u16,
            u16::from_le_bytes(record[2..4].try_into().unwrap())
        );
        for j in 0..2 {
            assert_eq!(
                (pairs[xy + j] as i8 as i16).to_le_bytes(),
                record[4 + j * 2..6 + j * 2]
            );
        }
        let off = self.offset(i);
        if self.lengths.is_empty() {
            assert_eq!(
                &self.data[off..off + expected.len()],
                expected,
                "direct picture"
            );
        } else {
            let end = off + self.lengths[i] as usize;
            if i == 0 {
                assert_eq!(off, 0, "first anchor");
            }
            assert_eq!(
                end,
                if i + 1 == self.len() {
                    self.data.len()
                } else {
                    self.offset(i + 1)
                },
                "stream extent"
            );
            assert_eq!(
                decode(&self.data[off..end], model, w as usize, h as usize),
                expected,
                "stream picture"
            );
        }
    }
}
