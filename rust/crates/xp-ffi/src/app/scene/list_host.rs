// SAFETY(unsafe_code): The bank submodule validates borrowed strings for these safe methods.
pub(in crate::app) mod bank;
use super::super::{settings::NativeHost, App};
use bank::Frozen;
use xp_ui::{
    scene::Error,
    settings::{
        root::Host,
        view::{Resources, Row},
    },
};

pub(in crate::app) struct Rows<'a> {
    entries: Frozen<'a>,
    host: NativeHost,
}
fn metric(n: i32) -> Result<i32, Error> {
    (0..=32767).contains(&n).then_some(n).ok_or(Error::Invalid)
}
impl<'a> Rows<'a> {
    pub(in crate::app) fn borrow(app: &'static App, entries: Frozen<'a>) -> Self {
        Self {
            entries,
            host: NativeHost { app },
        }
    }
}
impl Resources for Rows<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        self.entries.row(index)
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        metric(self.host.width(self.entries.text(h)?, f, b))
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        metric(self.host.height(self.entries.text(h)?, f, b, n, w))
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        metric(self.host.line(f))
    }
}
