#![forbid(unsafe_code)]
//! The platform lends disjoint regions of the published object. Its first
//! byte is not aligned like the mask. The radio and padding stay outside.
use super::values::{at, text, Field};
use core::sync::atomic::{AtomicU16, AtomicU8, Ordering::Relaxed};

pub const PREFIX: usize = at::keyboardLayouts.start();

#[derive(Clone, Copy)]
pub struct Settings<'a> {
    prefix: &'a [AtomicU8; PREFIX],
    layouts: &'a AtomicU16,
    resume: &'a AtomicU8,
}

impl<'a> Settings<'a> {
    pub fn new(
        prefix: &'a [AtomicU8; PREFIX],
        layouts: &'a AtomicU16,
        resume: &'a AtomicU8,
    ) -> Self {
        Self {
            prefix,
            layouts,
            resume,
        }
    }

    fn scalar(&self, field: Field) -> &AtomicU8 {
        if field == at::quickResumeSleepScreen {
            self.resume
        } else {
            assert!(field.len() == 1);
            &self.prefix[field.start()]
        }
    }

    #[inline(always)]
    pub fn get(&self, field: Field) -> u8 {
        self.scalar(field).load(Relaxed)
    }

    #[inline(always)]
    pub fn set(&self, field: Field, value: u8) {
        self.scalar(field).store(value, Relaxed)
    }

    pub fn layouts(&self) -> u16 {
        self.layouts.load(Relaxed)
    }

    pub fn set_layouts(&self, mask: u16) {
        self.layouts.store(mask, Relaxed)
    }

    fn name(&self, field: Field) -> &[AtomicU8] {
        assert!(field.len() > 1);
        &self.prefix[field.range()]
    }

    /// A document writer reads one byte at a time and can never scan
    /// beyond the end of a slot, even during concurrent replacement.
    pub fn name_byte(&self, field: Field, index: usize) -> u8 {
        self.name(field).get(index).map_or(0, |v| v.load(Relaxed))
    }

    pub fn is_empty(&self, field: Field) -> bool {
        self.name(field)[0].load(Relaxed) == 0
    }

    /// Compare to a caller-owned label. No view of the live bytes escapes.
    pub fn matches(&self, field: Field, label: &[u8]) -> bool {
        let src = self.name(field);
        label.len() < src.len()
            && src.iter().zip(label).all(|(a, b)| a.load(Relaxed) == *b)
            && src[label.len()].load(Relaxed) == 0
    }

    /// Always terminate even if the name changes while it is being copied.
    pub fn copy_name(&self, field: Field, out: &mut [u8]) {
        let src = self.name(field);
        let n = src.len().min(out.len());
        assert!(n != 0);
        for (dst, byte) in out[..n - 1].iter_mut().zip(src) {
            *dst = byte.load(Relaxed);
        }
        out[n - 1] = 0;
    }

    /// List choices replace only the name and its terminator. The SD reader
    /// family and document fields also clear the unused tail.
    pub fn replace_name(&self, field: Field, value: &[u8]) {
        let dst = self.name(field);
        let n = text(&value[..value.len().min(dst.len() - 1)]).len();
        for (byte, &v) in dst.iter().zip(&value[..n]) {
            byte.store(v, Relaxed);
        }
        dst[n].store(0, Relaxed);
    }

    pub fn put_text(&self, field: Field, value: &[u8]) {
        let dst = self.name(field);
        let value = text(&value[..value.len().min(dst.len() - 1)]);
        for (byte, value) in dst
            .iter()
            .zip(value.iter().copied().chain(core::iter::repeat(0)))
        {
            byte.store(value, Relaxed);
        }
    }
}

impl super::values::Get for Settings<'_> {
    #[inline(always)]
    fn get(&self, field: Field) -> u8 {
        Settings::get(self, field)
    }
}
impl super::values::Write for Settings<'_> {
    #[inline(always)]
    fn set(&mut self, field: Field, value: u8) {
        Settings::set(self, field, value)
    }
    fn put_text(&mut self, field: Field, value: &[u8]) {
        Settings::put_text(self, field, value)
    }
}
impl super::values::Document for Settings<'_> {
    fn is_empty(&self, field: Field) -> bool {
        Settings::is_empty(self, field)
    }
    fn layouts(&self) -> u16 {
        Settings::layouts(self)
    }
    fn set_layouts(&mut self, value: u16) {
        Settings::set_layouts(self, value)
    }
}
