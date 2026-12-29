// SAFETY(unsafe_code): Only a foreign caller may lend a live, synchronous table and its strings.
#![allow(unsafe_code)]
//! Compatibility table for the host oracles. Firmware owners lend Rust resources directly.
use crate::{
    reader_chrome::runtime::RowSlot,
    scene::Error,
    settings::{
        settings_ffi::DataRow,
        view::{Resources, Row},
    },
};
use core::ffi::{c_char, c_void};
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Services {
    pub context: *mut c_void,
    pub row: Option<unsafe extern "C" fn(*mut c_void, u16, *mut DataRow) -> u8>,
    pub width: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i32, u8) -> i32>,
    pub height: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i32, u8, u8, i16) -> i32>,
    pub line: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub count: u16,
    pub reserved: u16,
}

#[derive(Clone, Copy)]
pub struct Loan<'a>(&'a Services);

impl Services {
    /// # Safety
    /// Context, callbacks and terminated strings stay live for the loan. The callbacks
    /// do not retain the row destination or reenter their owner.
    pub unsafe fn borrow(&self) -> Loan<'_> {
        Loan(self)
    }
}

enum Query<'a> {
    Read(u16, &'a mut DataRow),
    Width(*const c_char, i32, u8),
    Height(*const c_char, i32, u8, u8, i16),
    Line(i32),
}

impl Loan<'_> {
    pub fn count(&self) -> u16 {
        self.0.count
    }
    fn query(&self, op: Query<'_>) -> Result<i32, Error> {
        let s = self.0;
        let c = s.context;
        // SAFETY: Only this loan supplies operands. Text came from the same table.
        let value = unsafe {
            match op {
                Query::Read(i, out) => i32::from(s.row.ok_or(Error::Invalid)?(c, i, out)),
                Query::Width(p, f, b) => s.width.ok_or(Error::Invalid)?(c, p, f, b),
                Query::Height(p, f, b, n, w) => s.height.ok_or(Error::Invalid)?(c, p, f, b, n, w),
                Query::Line(f) => s.line.ok_or(Error::Invalid)?(c, f),
            }
        };
        (0..=32767)
            .contains(&value)
            .then_some(value)
            .ok_or(Error::Invalid)
    }
    fn data(&self, index: u16) -> Result<DataRow, Error> {
        let mut row = DataRow::default();
        if index >= self.0.count
            || self.query(Query::Read(index, &mut row))? == 0
            || row.label.is_null()
        {
            return Err(Error::Invalid);
        }
        Ok(row)
    }
    fn text(&self, h: u32) -> Result<*const c_char, Error> {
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
}
impl Resources for Loan<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        self.data(index)?.project(index)
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        self.0.width.ok_or(Error::Invalid)?;
        self.query(Query::Width(self.text(h)?, f, b))
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        self.0.height.ok_or(Error::Invalid)?;
        self.query(Query::Height(self.text(h)?, f, b, n, w))
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        self.query(Query::Line(f))
    }
}
