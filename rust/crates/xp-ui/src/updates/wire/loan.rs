// SAFETY(unsafe_code): Only a foreign caller may lend a live, synchronous table and its strings.
#![allow(unsafe_code)]
//! Each call resolves an operand from the originating table, under its own loan.
use crate::{
    reader_chrome::runtime::RowSlot,
    scene::Error,
    settings::{
        settings_ffi::DataRow,
        view::{Resources, Row},
    },
};

use super::Loan;
use core::ffi::c_char;

fn metric(value: i32) -> Result<i32, Error> {
    (0..=32767)
        .contains(&value)
        .then_some(value)
        .ok_or(Error::Invalid)
}

enum Key {
    Row(u32),
    Label(u32),
}

impl crate::updates::Services {
    /// # Safety
    /// Both the row and the label context must be valid for the entire
    /// synchronous layout. No callback may retain arguments or reenter.
    pub(in crate::updates) unsafe fn borrow(&self) -> Loan<'_> {
        Loan(&self.rows, super::Labels::Updates(self))
    }
}

impl Loan<'_> {
    pub fn count(&self) -> u16 {
        self.0.count
    }
    fn data(&self, index: u16) -> Result<DataRow, Error> {
        if index >= self.0.count {
            return Err(Error::Invalid);
        }
        let read = self.0.row.ok_or(Error::Invalid)?;
        let mut row = DataRow::default();
        // SAFETY: The loan covers the context and the checked row is copied synchronously.
        let ok = unsafe { read(self.0.context, index, &mut row) };
        if ok == 0 || row.label.is_null() {
            return Err(Error::Invalid);
        }
        Ok(row)
    }

    fn label(&self, h: u32) -> Result<*const c_char, Error> {
        let (context, lookup) = match self.1 {
            super::Labels::Wifi(f) => (self.0.context, f),
            super::Labels::Updates(s) => (s.context, s.text),
        };
        let lookup = lookup.ok_or(Error::Invalid)?;
        // SAFETY: The loan pairs the lookup with its live context for every key.
        let text = unsafe { lookup(context, h) };
        (!text.is_null()).then_some(text).ok_or(Error::Invalid)
    }
    pub(in crate::updates) fn present(&self, h: u32) -> Result<bool, Error> {
        let text = self.label(h)?;
        // SAFETY: A non-null result includes at least the terminating byte.
        Ok(unsafe { *text } != 0)
    }
    fn text(&self, key: Key) -> Result<*const c_char, Error> {
        let h = match key {
            Key::Label(h) => return self.label(h),
            Key::Row(h) => h,
        };
        let (index, slot) = RowSlot::decode(h).ok_or(Error::Invalid)?;
        let row = self.data(index)?;
        let p = match slot {
            RowSlot::Label => row.label,
            RowSlot::Subtitle => row.subtitle,
            RowSlot::Value => row.value,
            RowSlot::Icon => return Err(Error::Invalid),
        };
        (!p.is_null()).then_some(p).ok_or(Error::Invalid)
    }

    fn measure(&self, key: Key, f: i32, b: u8) -> Result<i32, Error> {
        let width = self.0.width.ok_or(Error::Invalid)?;
        let text = self.text(key)?;
        // SAFETY: Only live strings from the same loan reach this width callback.
        metric(unsafe { width(self.0.context, text, f, b) })
    }
    fn wrapped(&self, key: Key, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        let height = self.0.height.ok_or(Error::Invalid)?;
        let text = self.text(key)?;
        // SAFETY: Only live strings from the same loan reach this wrap callback.
        metric(unsafe { height(self.0.context, text, f, b, n, w) })
    }
    pub(crate) fn label_width(&self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        self.measure(Key::Label(h), f, b)
    }
    pub fn label_height(&self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        self.wrapped(Key::Label(h), f, b, n, w)
    }
}
impl Resources for Loan<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        self.data(index)?.project(index)
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        self.measure(Key::Row(h), f, b)
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        self.wrapped(Key::Row(h), f, b, n, w)
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        let line = self.0.line.ok_or(Error::Invalid)?;
        // SAFETY: The borrowed context stays live while sampling the font.
        metric(unsafe { line(self.0.context, f) })
    }
}
