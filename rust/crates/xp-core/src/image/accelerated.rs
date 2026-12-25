//! ESP32-S3 kernels. Borrowed rows and target are only valid during the call.
use super::frame::{Target, Writer};
extern "C" {
    fn xp_image_dither_span(gray: *mut u8, count: usize, x: i32, y: i32);
    fn xp_image_rgb_span(rgb: *const u8, gray: *mut u8, count: usize);
    fn xp_image_bgr_span(bgr: *const u8, gray: *mut u8, count: usize);
    fn xp_image_index_span(packed: *const u8, indices: *mut u8, count: usize, bits: u8);
    fn xp_image_level_band(
        target: *const Target,
        x: i32,
        byte: i32,
        width: i32,
        rows: *const u8,
        valid: u8,
    );
    fn xp_image_packed_band(
        target: *const Target,
        x: i32,
        byte: i32,
        width: i32,
        rows: *const *const u8,
    );
}

pub(crate) fn rgb(rgb: &[u8], gray: &mut [u8]) {
    assert_eq!(rgb.len(), gray.len() * 3);
    unsafe { xp_image_rgb_span(rgb.as_ptr(), gray.as_mut_ptr(), gray.len()) }
}

pub(super) fn bgr(bgr: &[u8], gray: &mut [u8]) {
    assert!(bgr.len() >= gray.len() * 3);
    unsafe { xp_image_bgr_span(bgr.as_ptr(), gray.as_mut_ptr(), gray.len()) }
}

/// Most significant pixel first, for one, two and four bits.
pub(super) fn indices(packed: &[u8], indices: &mut [u8], bits: u8) {
    assert!(matches!(bits, 1 | 2 | 4));
    assert!(packed.len() * 8 >= indices.len() * usize::from(bits));
    unsafe { xp_image_index_span(packed.as_ptr(), indices.as_mut_ptr(), indices.len(), bits) }
}

fn fits(t: &Target, x: i32, y: i32, width: usize, count: usize) -> bool {
    let first = if t.orientation == 0 {
        i64::from(t.height) - i64::from(x) - width as i64
    } else {
        i64::from(x)
    };
    width > 0
        && width <= 2048
        && matches!(t.orientation, 0 | 2)
        && t.mode <= 2
        && !t.data.is_null()
        && t.origin >= 0
        && t.height > 0
        && t.rows > 0
        && t.stride > 0
        && t.width > 0
        && (t.width as usize).div_ceil(8) as i32 <= t.stride
        && t.rows as usize <= t.len / t.stride as usize
        && x >= 0
        && y >= 0
        && y as usize + count <= t.width as usize
        && first >= i64::from(t.origin)
        && first + width as i64 <= i64::from(t.origin) + i64::from(t.rows)
}

fn physical_x(target: &Target, y: i32) -> i32 {
    if target.orientation == 0 {
        y
    } else {
        target.width - 1 - y
    }
}

// One physical byte across at most eight logical rows. Keep levels only,
// never a target pointer, across separate PNG/GIF callbacks.
#[derive(Default)]
pub(super) struct Levels {
    rows: super::Vec<u8>,
    byte: u16,
    valid: u8,
    failed: bool,
}

impl Levels {
    pub fn pending(&self) -> bool {
        self.valid != 0
    }

    pub fn flush(&mut self, writer: &Writer, x: i32, width: i32) {
        let target = writer.target();
        if !self.pending() {
            return;
        }
        let byte = i32::from(self.byte);
        if fits(target, x, 0, width as usize, 1)
            && byte < target.stride
            && self.rows.len() == width as usize * 8
        {
            // SAFETY: Writer owns the current target loan. The band and row sizes were checked above.
            unsafe { xp_image_level_band(target, x, byte, width, self.rows.as_ptr(), self.valid) };
        }
        self.valid = 0;
    }

    pub fn row(&mut self, writer: &Writer, x: i32, y: i32, width: i32) -> Option<&mut [u8]> {
        let target = writer.target();
        if self.failed || !fits(target, x, y, width as usize, 1) {
            return None;
        }
        let px = physical_x(target, y);
        let byte = u16::try_from(px / 8).ok()?;
        if self.byte != byte {
            self.flush(writer, x, width);
        }
        self.byte = byte;
        let n = width as usize;
        if self.rows.len() < n * 8
            && self
                .rows
                .try_reserve_exact(n * 8 - self.rows.len())
                .is_err()
        {
            self.failed = true;
            return None;
        }
        self.rows.resize(n * 8, 3);
        let lane = (px & 7) as usize;
        self.valid |= 0x80 >> lane;
        Some(&mut self.rows[lane * n..(lane + 1) * n])
    }
}

pub(super) fn dither(row: &mut [u8], x: i32, y: i32) {
    unsafe { xp_image_dither_span(row.as_mut_ptr(), row.len(), x, y) }
}

/// Safety: the target must be exclusively writable for its advertised length.
pub(crate) unsafe fn replay(target: &Target, x: i32, y: i32, width: usize, data: &[u8]) -> bool {
    let stride = width.div_ceil(4);
    if stride == 0 || !fits(target, x, y, width, data.len() / stride) {
        return false;
    }
    let mut lanes = [core::ptr::null(); 8];
    for (i, row) in data.chunks_exact(stride).enumerate() {
        let sy = y + i as i32;
        let px = physical_x(target, sy);
        lanes[(px & 7) as usize] = row.as_ptr();
        if i + 1 == data.len() / stride || px & 7 == if target.orientation == 0 { 7 } else { 0 } {
            xp_image_packed_band(target, x, px / 8, width as i32, lanes.as_ptr());
            lanes.fill(core::ptr::null());
        }
    }
    true
}
