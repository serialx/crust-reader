// SAFETY(unsafe_code): The host pipeline borrows only the owned plane or one packed row at a time.
//! Host only. compare.py stages the shipping modules and inserts observations.
#![allow(dead_code, unused_imports)]
#[cfg(not(overlay_file))]
mod inflate;
#[cfg(not(overlay_file))]
mod png;
#[cfg(overlay_file)]
use xp_core::image::overlay as codec;
#[cfg(overlay_file)]
use xp_core::png;
#[cfg(overlay_file)]
mod overlay;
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

const STRIDE: usize = 132;
const BLOCK: usize = 62 * STRIDE;
const COUNT: usize = 13;

struct Page<'a> {
    #[cfg(not(overlay_file))]
    lifetime: std::marker::PhantomData<&'a ()>,
    #[cfg(overlay_file)]
    slice: Option<&'a mut codec::Slice>,
    blocks: Vec<Vec<u8>>,
    plane: Option<(u8, Vec<u8>)>,
}
impl Page<'_> {
    fn new(background: &[u8], kind: &str) -> Self {
        assert_eq!(background.len(), 528 * 792);
        let mut page = Self {
            #[cfg(not(overlay_file))]
            lifetime: std::marker::PhantomData,
            #[cfg(overlay_file)]
            slice: None,
            blocks: Vec::new(),
            plane: None,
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
        page.blocks = blocks;
        page
    }
    fn finish(self) -> Vec<u8> {
        if let Some((_, data)) = self.plane {
            return data;
        }
        let mut pixels = Vec::new();
        for bytes in &self.blocks {
            for &byte in bytes {
                for shift in [6, 4, 2, 0] {
                    pixels.push([16, 81, 157, 239][((byte >> shift) & 3) as usize]);
                }
            }
        }
        pixels
    }
}
impl ByteSink for Page<'_> {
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
unsafe impl Sink for Page<'_> {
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
        #[cfg(overlay_file)]
        if let Some(slice) = &mut self.slice {
            return slice.row(y);
        }
        if self.plane.is_some() {
            return None;
        }
        let i = y as usize / 62;
        let at = y as usize % 62 * STRIDE;
        let block = &mut self.blocks[i];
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
    let opened = png::Decoder::new(info, mode, src);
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
        out.0 = page.finish();
        return ok;
    }
    decoder.decode(src, |row, _| {
        println!("row {} {}", row.y, row.pixels.len());
        out.0.extend_from_slice(row.pixels);
        true
    })
}
#[cfg(overlay_file)]
fn main() {
    overlay::run();
}

#[cfg(not(overlay_file))]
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
