#![allow(unsafe_code)]
//! Shared operations on the two immutable Picco image planes.
#[derive(Clone, Copy)]
pub struct Overlay<'a> {
    pub frame: Option<&'a [u8]>,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Overlay<'_> {
    pub fn valid(self, width: u16, height: u16) -> bool {
        self.width != 0
            && self.height != 0
            && self.x < width
            && self.y < height
            && self.width <= width - self.x
            && self.height <= height - self.y
            && self
                .frame
                .is_none_or(|f| f.len() == usize::from(width / 8) * usize::from(height))
    }

    pub fn apply(self, index: usize, stride: usize, original: u8) -> u8 {
        let Some(frame) = self.frame else {
            return original;
        };
        let row = (index / stride) as u16;
        if row < self.y || row >= self.y + self.height {
            return original;
        }
        let column = (index % stride * 8) as u16;
        let left = self.x.saturating_sub(column).min(8);
        let right = (self.x + self.width).saturating_sub(column).min(8);
        let mask = ((0xffu16 >> left) ^ (0xffu16 >> right)) as u8;
        (original & !mask) | (frame[index] & mask)
    }
}

pub fn correct_old(old: &mut [u8], mask: &[u8], target: &[u8]) {
    for ((old, mask), target) in old.iter_mut().zip(mask).zip(target) {
        *old = (*old & !mask) | (!target & mask);
    }
}

/// The SDK owns the PSRAM charge map. Finishing can change all three planes.
pub trait Text {
    fn high(&self) -> &[u8];
    fn low(&self) -> &[u8];
    fn base(&self) -> &[u8];
    fn finish(&mut self, doses: [i32; 4]);
    fn mask(&self, output: &mut [u8]);
}

/// Borrowed SDK helper for one synchronous text operation.
#[repr(C)]
pub struct TextSource {
    context: *mut core::ffi::c_void,
    size: u32,
    high: *const u8,
    low: *const u8,
    base: *const u8,
    finish: Option<unsafe extern "C" fn(*mut core::ffi::c_void, i32, i32, i32, i32)>,
    mask: Option<unsafe extern "C" fn(*mut core::ffi::c_void, *mut u8)>,
}

impl TextSource {
    /// # Safety
    /// The caller provides live plane spans and callbacks for the duration of
    /// the request. Only finish may mutate the planes, outside their borrows.
    pub unsafe fn borrow<'a>(ptr: *const u8, len: u32, size: usize) -> Option<&'a mut Self> {
        if ptr.is_null()
            || len as usize != core::mem::size_of::<Self>()
            || !ptr.cast::<Self>().is_aligned()
        {
            return None;
        }
        let source = &mut *ptr.cast_mut().cast::<Self>();
        if source.size as usize != size
            || source.context.is_null()
            || source.high.is_null()
            || source.low.is_null()
            || source.base.is_null()
            || source.finish.is_none()
            || source.mask.is_none()
        {
            return None;
        }
        Some(source)
    }
}
impl Text for TextSource {
    fn high(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.high, self.size as usize) }
    }
    fn low(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.low, self.size as usize) }
    }
    fn base(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.base, self.size as usize) }
    }
    fn finish(&mut self, [a, b, c, d]: [i32; 4]) {
        unsafe { self.finish.unwrap()(self.context, a, b, c, d) }
    }
    fn mask(&self, output: &mut [u8]) {
        assert_eq!(output.len(), self.size as usize);
        unsafe { self.mask.unwrap()(self.context, output.as_mut_ptr()) }
    }
}
