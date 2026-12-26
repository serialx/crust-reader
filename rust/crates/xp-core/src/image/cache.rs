#![forbid(unsafe_code)]
extern crate alloc;
use super::Diagnostic;
use alloc::{boxed::Box, vec::Vec};

/// Rows reach the file in runs that end on this file offset multiple: SdFat then writes whole
/// sectors without its single data cache sector, which the decoder's own reads use.
pub const STAGE_BYTES: usize = 4096;

/// Stores the levels of columns `x0..x1` in a packed 2-bit row, leftmost pixel in the high bits,
/// as `PixelCacheWriter::pixel` would one at a time. `level(x & 3)` is called once per column in
/// order, also for negative columns, which the row drops.
#[inline(always)]
#[optimize(speed)]
pub fn pack_row(out: &mut [u8], x0: i32, x1: i32, mut level: impl FnMut(usize) -> u8) {
    let end = x1.min(out.len() as i32 * 4);
    let mut x = x0;
    while x < end {
        if x >= 0 && x & 3 == 0 && x + 4 <= end {
            let mut packed = 0;
            for lane in 0..4 {
                packed = packed << 2 | (level(lane) & 3);
            }
            out[x as usize / 4] = packed;
            x += 4;
            continue;
        }
        let value = level(x as usize & 3);
        if x >= 0 {
            let shift = 6 - (x & 3) * 2;
            let byte = &mut out[x as usize / 4];
            *byte = (*byte & !(3 << shift)) | ((value & 3) << shift);
        }
        x += 1;
    }
}

pub trait ByteSink {
    fn image_diagnostic(&mut self, _event: Diagnostic, _a: u32, _b: u32, _c: u32, _d: u32) {}
    fn open(&mut self) -> bool;
    fn write(&mut self, bytes: &[u8]) -> bool;
    fn close(&mut self) -> bool;
    fn abort(&mut self);
}

#[derive(Default)]
pub struct PixelCacheWriter {
    buffer: Vec<u8>,
    bytes_per_row: usize,
    width: i32,
    height: i32,
    rows: i32,
    // First band row; rows above it are in the file (or the stage).
    start: i32,
    pub active: bool,
    opened: bool,
    // Rows on their way to the file, indexed by file offset modulo STAGE_BYTES; None when the
    // allocation failed, and rows then go to the sink one by one.
    stage: Option<Box<[u8; STAGE_BYTES]>>,
}

#[inline(never)]
fn new_stage() -> Option<Box<[u8; STAGE_BYTES]>> {
    let mut stage = Vec::new();
    stage.try_reserve_exact(STAGE_BYTES).ok()?;
    stage.resize(STAGE_BYTES, 0);
    stage.into_boxed_slice().try_into().ok()
}

// Appends `bytes`, which start at file offset `end`, to the stage and writes the stage whenever
// the file offset reaches a STAGE_BYTES multiple.
fn emit(
    stage: &mut Option<Box<[u8; STAGE_BYTES]>>,
    mut end: usize,
    sink: &mut impl ByteSink,
    mut bytes: &[u8],
) -> bool {
    let Some(buffer) = stage.as_mut() else {
        return sink.write(bytes);
    };
    while !bytes.is_empty() {
        let offset = end % STAGE_BYTES;
        let (head, rest) = bytes.split_at((STAGE_BYTES - offset).min(bytes.len()));
        buffer[offset..offset + head.len()].copy_from_slice(head);
        end += head.len();
        bytes = rest;
        if end % STAGE_BYTES == 0 && !flush(buffer, end, sink) {
            return false;
        }
    }
    true
}

// Writes the staged bytes of the current STAGE_BYTES block; the header was written directly.
fn flush(buffer: &[u8; STAGE_BYTES], end: usize, sink: &mut impl ByteSink) -> bool {
    let block = (end - 1) / STAGE_BYTES * STAGE_BYTES;
    let from = block.max(4) - block;
    let to = end - block;
    from >= to || sink.write(&buffer[from..to])
}

impl PixelCacheWriter {
    pub fn begin(
        &mut self,
        sink: &mut impl ByteSink,
        width: i32,
        height: i32,
        max_rows: i32,
    ) -> bool {
        if width <= 0 || height <= 0 || width > 32767 || height > 32767 || max_rows <= 0 {
            return false;
        }
        self.bytes_per_row = (width as usize).div_ceil(4);
        self.width = width;
        self.height = height;
        // Keep a full MCU block plus slack, with a 16-row minimum and 24 KiB band cap.
        self.rows = (max_rows + 2)
            .max(16)
            .min(height)
            .min((24576 / self.bytes_per_row).max(1) as i32);
        if self.rows < max_rows {
            sink.image_diagnostic(
                Diagnostic::CacheBand,
                self.rows as u32,
                max_rows as u32,
                width as u32,
                height as u32,
            );
            return false;
        }
        // The spare row stays zero for gaps and final padding; pixel() cannot write it.
        let bytes = (self.rows as usize + 1) * self.bytes_per_row;
        if self.buffer.try_reserve_exact(bytes).is_err() {
            sink.image_diagnostic(Diagnostic::CacheAllocation, bytes as u32, 0, 0, 0);
            return false;
        }
        self.buffer.resize(bytes, 0);
        if !sink.open() {
            sink.image_diagnostic(Diagnostic::CacheOpen, 0, 0, 0, 0);
            self.buffer = Vec::new();
            return false;
        }
        self.opened = true;
        if !sink.write(&(width as u16).to_le_bytes()) || !sink.write(&(height as u16).to_le_bytes())
        {
            sink.image_diagnostic(Diagnostic::CacheHeader, 0, 0, 0, 0);
            self.abort(sink);
            return false;
        }
        // A missing stage only costs speed: rows are then written one by one.
        self.stage = new_stage();
        sink.image_diagnostic(
            Diagnostic::CacheStarted,
            width as u32,
            height as u32,
            self.rows as u32,
            0,
        );
        self.active = true;
        true
    }

    pub fn advance(&mut self, sink: &mut impl ByteSink, top: i32) -> bool {
        if !self.active {
            return false;
        }
        if top <= self.start {
            return true;
        }
        // Decoder blocks arrive in raster order: rows below the next top are final.
        let top = top.min(self.height);
        for row in self.start..top {
            let index = (row - self.start).min(self.rows) as usize * self.bytes_per_row;
            let end = self.offset(row);
            let bytes = &self.buffer[index..index + self.bytes_per_row];
            if !emit(&mut self.stage, end, sink, bytes) {
                sink.image_diagnostic(Diagnostic::CacheRow, row as u32, 0, 0, 0);
                self.active = false;
                return false;
            }
        }
        self.start = top;
        self.buffer[..self.rows as usize * self.bytes_per_row].fill(0);
        true
    }

    #[inline(always)]
    pub fn pixel(&mut self, x: i32, y: i32, value: u8) {
        let row = y - self.start;
        if row < 0 || row >= self.rows || x < 0 || x as usize / 4 >= self.bytes_per_row {
            return;
        }
        let index = row as usize * self.bytes_per_row + x as usize / 4;
        if let Some(byte) = self.buffer.get_mut(index) {
            let shift = 6 - (x & 3) * 2;
            *byte = (*byte & !(3 << shift)) | ((value & 3) << shift);
        }
    }

    /// The packed band row that `pixel(_, y, _)` writes, or None where `pixel` drops the write.
    #[inline(always)]
    pub fn row_mut(&mut self, y: i32) -> Option<&mut [u8]> {
        let row = y - self.start;
        if row < 0 || row >= self.rows {
            return None;
        }
        let index = row as usize * self.bytes_per_row;
        self.buffer.get_mut(index..index + self.bytes_per_row)
    }

    pub fn finish(&mut self, sink: &mut impl ByteSink) -> bool {
        if !self.active {
            self.abort(sink);
            return false;
        }
        for row in self.start..self.height {
            let local = row - self.start;
            let index = if local >= 0 && local < self.rows {
                local
            } else {
                self.rows
            } as usize
                * self.bytes_per_row;
            let end = self.offset(row);
            let bytes = &self.buffer[index..index + self.bytes_per_row];
            if !emit(&mut self.stage, end, sink, bytes) {
                sink.image_diagnostic(Diagnostic::CacheRow, row as u32, 0, 0, 0);
                self.abort(sink);
                return false;
            }
        }
        let end = self.offset(self.height);
        let staged = self.stage.as_ref().filter(|_| end % STAGE_BYTES != 0);
        if staged.is_some_and(|buffer| !flush(buffer, end, sink)) {
            sink.image_diagnostic(Diagnostic::CacheRow, self.height as u32, 0, 0, 0);
            self.abort(sink);
            return false;
        }
        self.stage = None;
        if !sink.close() {
            sink.image_diagnostic(Diagnostic::CacheClose, 0, 0, 0, 0);
            self.abort(sink);
            return false;
        }
        sink.image_diagnostic(
            Diagnostic::CacheWritten,
            self.width as u32,
            self.height as u32,
            (4 + self.bytes_per_row * self.height as usize) as u32,
            0,
        );
        self.opened = false;
        self.active = false;
        true
    }

    // File offset of `row`: rows follow the 4-byte header in order.
    fn offset(&self, row: i32) -> usize {
        4 + row as usize * self.bytes_per_row
    }

    pub fn abort(&mut self, sink: &mut impl ByteSink) {
        self.stage = None;
        if self.opened {
            sink.abort();
        }
        self.opened = false;
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Card {
        file: Option<Vec<u8>>,
        writes: Vec<(usize, usize)>,
        fail_at: Option<usize>,
    }
    impl ByteSink for Card {
        fn open(&mut self) -> bool {
            self.file = Some(Vec::new());
            true
        }
        fn write(&mut self, bytes: &[u8]) -> bool {
            let file = self.file.as_mut().unwrap();
            self.writes.push((file.len(), bytes.len()));
            if self.fail_at.is_some_and(|n| self.writes.len() > n) {
                return false;
            }
            file.extend_from_slice(bytes);
            true
        }
        fn close(&mut self) -> bool {
            true
        }
        fn abort(&mut self) {
            self.file = None;
        }
    }

    // Decoder-like blocks: each advance flushes the rows above the next block.
    fn run(width: i32, height: i32, staged: bool, card: &mut Card) -> bool {
        let mut writer = PixelCacheWriter::default();
        assert!(writer.begin(card, width, height, 9));
        if !staged {
            writer.stage = None;
        }
        let mut y = 0;
        while y < height {
            let top = (y + 7).min(height);
            for row in y..top {
                if let Some(out) = writer.row_mut(row) {
                    for (i, byte) in out.iter_mut().enumerate() {
                        *byte = (row as usize * 31 + i * 7) as u8;
                    }
                }
            }
            if !writer.advance(card, top) {
                break;
            }
            // Rows the decoder skipped stay the zero spare row.
            y = top + if y % 3 == 0 { 2 } else { 0 };
        }
        writer.finish(card)
    }

    #[test]
    fn staged_rows_are_the_unstaged_bytes_in_sector_runs() {
        for (width, height) in [(512, 682), (37, 50), (766, 498), (4, 2000), (2048, 31)] {
            let (mut direct, mut staged) = (Card::default(), Card::default());
            assert!(run(width, height, false, &mut direct));
            assert!(run(width, height, true, &mut staged));
            assert_eq!(staged.file, direct.file, "{width}x{height}");
            let len = staged.file.as_ref().unwrap().len();
            assert_eq!(len, 4 + (width as usize).div_ceil(4) * height as usize);
            // Header write, then runs that end on STAGE_BYTES offsets, then the tail.
            let (last, rows) = staged.writes[2..].split_last().unwrap();
            for &(at, n) in rows {
                assert_eq!((at + n) % STAGE_BYTES, 0, "{width}x{height}");
            }
            assert_eq!(last.0 + last.1, len);
        }
    }

    #[test]
    fn failed_staged_writes_remove_the_file() {
        for fail_at in 2..24 {
            let mut card = Card {
                fail_at: Some(fail_at),
                ..Card::default()
            };
            assert!(!run(512, 682, true, &mut card));
            assert!(card.file.is_none(), "{fail_at}");
        }
    }
}
