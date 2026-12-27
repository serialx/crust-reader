// SAFETY(unsafe_code): The host sink owns the plane until finish or lends one packed row at a time.
//! Host only. compare.py stages the shipping modules and inserts observations.
#![allow(dead_code, unused_imports)]
mod inflate;
mod png;
use png::{Diagnostic, Mode, Source};
use std::{
    env, fs,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use xp_core::{
    crc32,
    image::{self, cache::ByteSink, frame::Target, PackedRow, Pipeline, Sink},
};

static REQUEST: AtomicUsize = AtomicUsize::new(0);
static REFUSE: AtomicUsize = AtomicUsize::new(0);
fn request(bytes: usize) -> bool {
    if bytes == 0 {
        return true;
    }
    let n = REQUEST.fetch_add(1, Relaxed) + 1;
    let ok = n != REFUSE.load(Relaxed);
    println!("request {n} {bytes} {ok}");
    ok
}

struct Input(Vec<u8>);
impl Source for Input {
    fn read(&mut self, offset: u32, out: &mut [u8]) -> usize {
        let bytes = self.0.get(offset as usize..).unwrap_or_default();
        let n = out.len().min(bytes.len());
        out[..n].copy_from_slice(&bytes[..n]);
        println!("read {offset} {} {n}", out.len());
        n
    }
    fn len(&self) -> u32 {
        self.0.len() as u32
    }
    fn progress(&mut self) {
        println!("progress")
    }
    fn diagnostic(&mut self, e: Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        println!("diagnostic {} {a} {b} {c} {d}", e as u32);
    }
}

#[derive(Default)]
struct Output(Vec<u8>);
impl png::bmp::Output for Output {
    fn write(&mut self, bytes: &[u8]) -> bool {
        println!("bmp {}", bytes.len());
        self.0.extend_from_slice(bytes);
        true
    }
    fn yield_rows(&mut self) {
        println!("yield")
    }
    fn diagnostic(&mut self, e: Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        println!("bmp-diagnostic {} {a} {b} {c} {d}", e as u32);
    }
}

// Price a temporary lossless representation of a 62-row X3 block.
// Counts never cross a row. An overfull block is an explicit refusal.
const STRIDE: usize = 132;
const BLOCK: usize = 62 * STRIDE;
const LIMIT: usize = BLOCK / 2;
const COUNT: usize = 13;
const RETAINED: usize = 8;
const TAIL: usize = 792 * STRIDE - RETAINED * BLOCK;

fn slot(i: usize) -> std::ops::Range<usize> {
    let start = i % 2 * LIMIT;
    start..start + LIMIT
}

// Only the first block needs in-place packing. Reject before a write
// could overtake unread input. All later blocks write into earlier ones.
fn first(block: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    let mut pos = 0;
    while pos < block.len() {
        let end = (pos / STRIDE + 1) * STRIDE;
        let value = block[pos];
        let count = block[pos..end].iter().take_while(|&&v| v == value).count();
        pos += count;
        if n + 2 > pos || n + 2 > LIMIT {
            return None;
        }
        block[n..n + 2].copy_from_slice(&[count as u8, value]);
        n += 2;
    }
    Some(n)
}
fn encode(src: &[u8], dst: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    for row in src.chunks(STRIDE) {
        let mut rest = row;
        while let Some(&value) = rest.first() {
            let count = rest.iter().take_while(|&&v| v == value).count();
            dst.get_mut(n..n + 2)?
                .copy_from_slice(&[count as u8, value]);
            rest = &rest[count..];
            n += 2;
        }
    }
    Some(n)
}
fn expand(src: &[u8], dst: &mut [u8]) -> bool {
    let mut n = 0;
    for pair in src.chunks_exact(2) {
        let end = n + pair[0] as usize;
        let Some(part) = dst.get_mut(n..end) else {
            return false;
        };
        part.fill(pair[1]);
        n = end;
    }
    n == dst.len() && src.len().is_multiple_of(2)
}

struct Page {
    blocks: Vec<Vec<u8>>,
    plane: Option<(u8, Vec<u8>)>,
    active: Vec<u8>,
    sizes: [usize; COUNT],
    index: Option<usize>,
    compact: bool,
}
impl Page {
    fn new(background: &[u8], kind: &str) -> Self {
        assert_eq!(background.len(), 528 * 792);
        let compact = kind == "compact";
        let mut page = Self {
            blocks: Vec::new(),
            plane: None,
            active: Vec::new(),
            sizes: [0; COUNT],
            index: None,
            compact,
        };
        if matches!(kind, "lsb" | "msb") {
            // Model the native, already replayed BW bands before the PNG pass.
            let mut data = vec![0u8; 528 * 99];
            for (y, row) in background.chunks_exact(528).enumerate() {
                for (x, &gray) in row.iter().enumerate() {
                    assert!(matches!(gray, 16 | 239));
                    if gray == 239 {
                        data[(527 - x) * 99 + y / 8] |= 128 >> (y % 8);
                    }
                }
            }
            page.plane = Some((if kind == "lsb" { 1 } else { 2 }, data));
            return page;
        }
        let mut blocks = Vec::with_capacity(COUNT);
        for band in background.chunks(BLOCK * 4) {
            let mut bytes = Vec::with_capacity(band.len() / 4);
            for four in band.chunks_exact(4) {
                bytes.push(four.iter().fold(0u8, |v, &gray| {
                    v << 2
                        | match gray {
                            16 => 0,
                            239 => 3,
                            _ => panic!("expected BW"),
                        }
                }));
            }
            blocks.push(bytes);
        }
        let sizes = &mut page.sizes;
        if compact {
            sizes[0] = first(&mut blocks[0]).expect("first background block");
            println!("background 0 {}", sizes[0]);
            for i in 1..COUNT {
                let (prev, rest) = blocks.split_at_mut(i);
                sizes[i] = encode(&rest[0], &mut prev[i / 2][slot(i)]).expect("background block");
                println!("background {i} {}", sizes[i]);
            }
            // Retain seven pairs of slots and one working block. The last
            // four full blocks and short tail go back before the window.
            blocks.truncate(RETAINED);
            page.active = blocks.pop().unwrap();
        }
        page.blocks = blocks;
        page
    }
    fn flush(&mut self) {
        if let Some(i) = self.index.take() {
            let dst = &mut self.blocks[i / 2][slot(i)];
            let n = encode(&self.active, dst).expect("painted block too large");
            println!("painted {i} {n}");
            self.sizes[i] = n;
        }
    }
    fn load(&mut self, i: usize) {
        self.active.resize(BLOCK.min(792 * STRIDE - i * BLOCK), 0);
        let src = &self.blocks[i / 2][slot(i)][..self.sizes[i]];
        assert!(expand(src, &mut self.active));
    }
    fn finish(mut self, loan: &mut [u8]) -> Vec<u8> {
        if let Some((_, data)) = self.plane {
            return data;
        }
        self.flush();
        // The decoder is gone. Restore the five released blocks in its
        // loan and the other eight in reverse order before any panel work.
        if self.compact {
            self.active.resize(BLOCK, 0);
            self.blocks.push(self.active);
            let (tail, spare) = loan.split_at_mut(TAIL);
            for (i, dst) in (RETAINED..COUNT).zip(tail.chunks_mut(BLOCK)) {
                assert!(expand(&self.blocks[i / 2][slot(i)][..self.sizes[i]], dst));
            }
            for i in (1..RETAINED).rev() {
                let (prev, rest) = self.blocks.split_at_mut(i);
                assert!(expand(&prev[i / 2][slot(i)][..self.sizes[i]], &mut rest[0]));
            }
            let saved = &mut spare[..self.sizes[0]];
            saved.copy_from_slice(&self.blocks[0][..self.sizes[0]]);
            assert!(expand(saved, &mut self.blocks[0]));
        }
        let mut pixels = Vec::new();
        let tail = if self.compact { &loan[..TAIL] } else { &[] };
        for bytes in self
            .blocks
            .iter()
            .map(Vec::as_slice)
            .chain(tail.chunks(BLOCK))
        {
            for &byte in bytes {
                for shift in [6, 4, 2, 0] {
                    pixels.push([16, 81, 157, 239][((byte >> shift) & 3) as usize]);
                }
            }
        }
        pixels
    }
}
impl ByteSink for Page {
    fn open(&mut self) -> bool {
        unreachable!()
    }
    fn write(&mut self, _: &[u8]) -> bool {
        unreachable!()
    }
    fn close(&mut self) -> bool {
        unreachable!()
    }
    fn abort(&mut self) {}
}
// SAFETY: A plane owns its exclusive buffer until finish and never lends packed
// rows. Packed destinations have an inert target and lend one row at a time.
unsafe impl Sink for Page {
    fn target(&mut self) -> Target {
        if let Some((mode, data)) = &mut self.plane {
            return Target {
                data: data.as_mut_ptr(),
                len: data.len(),
                stride: 99,
                origin: 0,
                rows: 528,
                width: 792,
                height: 528,
                mode: *mode,
                orientation: 0,
                absolute: 1,
            };
        }
        Target {
            data: std::ptr::null_mut(),
            len: 0,
            stride: 0,
            origin: 0,
            rows: 0,
            width: 0,
            height: 0,
            mode: 0,
            orientation: 0,
            absolute: 0,
        }
    }
    fn packed_row(&mut self, y: i32) -> Option<PackedRow<'_>> {
        if self.plane.is_some() {
            return None;
        }
        let i = y as usize / 62;
        let at = y as usize % 62 * STRIDE;
        if self.compact && self.index != Some(i) {
            self.flush();
            self.load(i);
            self.index = Some(i);
        }
        let block = if self.compact {
            &mut self.active
        } else {
            &mut self.blocks[i]
        };
        Some(PackedRow {
            levels: &mut block[at..at + STRIDE],
            coverage: None,
        })
    }
}
fn run(src: &mut Input, kind: &str, bg: Option<&String>, out: &mut Output) -> bool {
    let mode = if kind == "bmp" {
        Mode::Bmp
    } else {
        Mode::Frame
    };
    let Some(info) = png::info(src, mode) else {
        return false;
    };
    let page = bg.map(|path| Page::new(&fs::read(path).unwrap(), kind));
    let mut loan = Vec::new();
    let opened = if kind == "compact" {
        let n = png::scratch_size().max(TAIL + LIMIT);
        println!("loan {n}");
        loan.resize(n, 0);
        png::Decoder::with_scratch(info, mode, Some(&mut loan), src)
    } else {
        png::Decoder::new(info, mode, src)
    };
    let Some(mut decoder) = opened else {
        return false;
    };
    if mode == Mode::Bmp {
        return png::bmp::convert(
            &mut decoder,
            src,
            png::bmp::Config {
                width: 0,
                height: 0,
                one_bit: false,
                crop: false,
                original_thresholds: false,
                levels: [0; 4],
            },
            out,
        );
    }
    if let Some(mut page) = page {
        let config = image::Config {
            x: 0,
            y: 0,
            max_width: 528,
            max_height: 792,
            screen_width: 528,
            screen_height: 792,
            crop_x: 0.,
            crop_y: 0.,
            exact: 0,
            dither: 0,
            alpha: 1,
            kind: 0,
        };
        let mut pipeline = Pipeline::new(config, 528, 792, false, &mut page).unwrap();
        assert!(pipeline.prepare(&mut page));
        let ok = decoder.decode(src, |row, _| pipeline.row(row, &mut page));
        if ok {
            pipeline.finish(&mut page);
        }
        pipeline.abort(&mut page);
        drop(decoder);
        drop(pipeline);
        out.0 = page.finish(&mut loan);
        return ok;
    }
    decoder.decode(src, |row, _| {
        println!("row {} {}", row.y, row.pixels.len());
        out.0.extend_from_slice(row.pixels);
        true
    })
}
fn main() {
    let args: Vec<_> = env::args().collect();
    REFUSE.store(args[4].parse().unwrap(), Relaxed);
    let mut src = Input(fs::read(&args[1]).unwrap());
    let mut out = Output::default();
    let ok = run(&mut src, &args[2], args.get(5), &mut out);
    println!("result {ok}");
    println!("steps {}", miniz_oxide::STEPS.load(Relaxed));
    fs::write(&args[3], out.0).unwrap();
}
