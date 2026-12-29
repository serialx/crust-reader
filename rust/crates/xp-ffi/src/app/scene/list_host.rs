// SAFETY(unsafe_code): A render owner lends its initialized row bank and all backing strings together.
use super::super::{settings::NativeHost, App};
use core::ffi::CStr;
use xp_ui::{
    reader_chrome::runtime::RowSlot,
    scene::Error,
    settings::{
        root::Host,
        settings_ffi::DataRow,
        view::{Resources, Row},
    },
};

pub(in crate::app) struct Rows<'a> {
    entries: &'a [DataRow],
    host: NativeHost,
}
fn metric(n: i32) -> Result<i32, Error> {
    (0..=32767).contains(&n).then_some(n).ok_or(Error::Invalid)
}
impl<'a> Rows<'a> {
    /// # Safety
    /// The owner keeps all non-null entries immutable and terminated for the
    /// whole slice loan. Release the loan before recording or changing rows.
    pub(in crate::app) unsafe fn borrow(app: &'static App, entries: &'a [DataRow]) -> Self {
        Self {
            entries,
            host: NativeHost { app },
        }
    }
    fn data(&self, index: u16) -> Result<&DataRow, Error> {
        self.entries.get(usize::from(index)).ok_or(Error::Invalid)
    }
    fn text(&self, h: u32) -> Result<&CStr, Error> {
        let (index, slot) = RowSlot::decode(h).ok_or(Error::Invalid)?;
        let row = self.data(index)?;
        let p = match slot {
            RowSlot::Label => row.label,
            RowSlot::Subtitle => row.subtitle,
            RowSlot::Value => row.value,
            RowSlot::Icon => return Err(Error::Invalid),
        };
        if row.label.is_null() || p.is_null() {
            return Err(Error::Invalid);
        }
        // SAFETY: borrow requires a live terminated string for every present cell.
        Ok(unsafe { CStr::from_ptr(p) })
    }
}
impl Resources for Rows<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        self.data(index)?.project(index)
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        metric(self.host.width(self.text(h)?, f, b))
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        metric(self.host.height(self.text(h)?, f, b, n, w))
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        metric(self.host.line(f))
    }
}
