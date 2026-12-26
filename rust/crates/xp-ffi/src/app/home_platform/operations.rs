#![forbid(unsafe_code)]

/// A failed open still owns a file. Do not seek, read or query its size.
#[allow(dead_code)]
pub(super) trait Index {
    fn is_open(&mut self) -> bool;
    fn size(&mut self) -> u64;
    fn seek(&mut self, at: u32) -> bool;
    fn read(&mut self, bytes: &mut [u8]) -> i32;

    fn header(&mut self, bytes: &mut [u8; 64]) -> u64 {
        if self.is_open() && self.read(bytes) == bytes.len() as i32 {
            self.size()
        } else {
            0
        }
    }

    fn row(&mut self, at: u32, bytes: &mut [u8]) -> bool {
        self.seek(at) && self.read(bytes) == bytes.len() as i32
    }
}

pub(super) fn ribbon(x: i16, y: i16, w: i16, h: i16, paint: u8) -> ([i32; 5], [i32; 5], bool) {
    let [x, y, w, h] = [x, y, w, h].map(i32::from);
    (
        [x, x + w, x + w, x + w / 2, x],
        [y, y, y + h, y + h - h / 3, y + h],
        paint != 1,
    )
}
