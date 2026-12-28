//! The rows of the settings web page: the table of all settings, with the
//! fonts and dictionaries of the card as they were when the request started.
use super::{
    alloc::vec::Vec,
    config::{Setting, REFUSED},
    Span,
};
use crate::settings::table::label;
use crate::settings::{
    folders::Folders,
    table::{board, record, Web},
};
use core::ffi::{c_char, CStr};
use crust_app::settings::store::{
    files::{Files, Label},
    schema::{Board, Kind, Row, NO_GROUP, TABLE},
    values::Read,
};
/// The names of the font families, each with a final NUL.
#[derive(Default)]
struct Names {
    bytes: Vec<u8>,
    count: usize,
}
impl Names {
    fn copy<'a>(names: impl Iterator<Item = &'a CStr> + Clone) -> Option<Self> {
        let mut bytes = Vec::new();
        let size = names.clone().map(|n| n.to_bytes_with_nul().len()).sum();
        bytes.try_reserve_exact(size).ok()?;
        let mut count = 0;
        for name in names {
            bytes.extend_from_slice(name.to_bytes_with_nul());
            count += 1;
        }
        Some(Self { bytes, count })
    }
}

pub(super) struct Rows {
    folders: Folders,
    families: Names,
    sizes: [u32; 8],
    board: Board,
    // The text of the last size, until the next one.
    points: [u8; 6],
}
impl Files for Rows {
    fn families(&self) -> usize {
        self.families.count
    }
    fn family(&self, index: usize) -> &[u8] {
        let mut names = self.families.bytes.split(|&b| b == 0);
        names.nth(index).unwrap_or_default()
    }
    fn sizes(&self) -> &[u32; 8] {
        &self.sizes
    }
    fn dictionaries(&self) -> usize {
        self.folders.count()
    }
    fn dictionary(&self, index: usize) -> &[u8] {
        self.folders.name(index).to_bytes()
    }
}

type Translate = fn(u16) -> *const c_char;
fn text(tr: Translate, id: u16) -> Span {
    Span::new(unsafe { CStr::from_ptr(tr(id)) }.to_bytes())
}

impl Rows {
    pub fn new(folders: Folders) -> Self {
        let board = board(folders.count() != 0);
        Self {
            folders,
            families: Names::default(),
            sizes: [0; 8],
            board,
            points: [0; 6],
        }
    }
    /// Copy the font names, because the catalog can change while a slow client
    /// reads the answer. Returns the number of rows, or `REFUSED`.
    pub fn fonts<'a>(
        &mut self,
        names: impl Iterator<Item = &'a CStr> + Clone,
        sizes: [u32; 8],
    ) -> usize {
        let Some(families) = Names::copy(names) else {
            return REFUSED;
        };
        self.families = families;
        self.sizes = sizes;
        TABLE.len()
    }
    pub fn row(&self, index: usize) -> Option<&'static Row> {
        TABLE.get(index).filter(|row| row.on_web(self.board))
    }
    /// Describe a row. A row that this board does not show stays hidden.
    #[inline(never)]
    pub fn describe(&self, index: usize, read: bool, tr: Translate, out: &mut Setting) {
        *out = Setting::EMPTY;
        let Some(row) = self.row(index) else {
            out.hidden = true;
            return;
        };
        out.key = Span::new(row.key.name().as_bytes());
        out.name = text(tr, label(row.name));
        if row.group != NO_GROUP {
            out.category = text(tr, label(row.group));
        }
        out.kind = 1;
        match row.kind {
            Kind::Toggle => out.kind = 0,
            Kind::Range(min, max, step) => {
                out.kind = 2;
                (out.min, out.max, out.step) = (min.into(), max.into(), step.into());
            }
            Kind::Text(capacity) => {
                out.kind = 3;
                out.string_capacity = capacity.into();
                if read {
                    out.text = Span::new(Web(record()).text(row.at));
                    out.has_value = true;
                }
                return;
            }
            Kind::SyncText(secret) => {
                out.kind = 3;
                out.obfuscated = secret;
                return;
            }
            _ => {
                out.options = row.choices(self.board, self) as u32;
                out.off_on = row.off_on();
            }
        }
        if read && !matches!(row.kind, Kind::SyncChoice(_)) {
            out.value = row.read(self.board, self, &Web(record())).into();
            out.has_value = true;
        }
    }
    pub fn option(&mut self, index: usize, choice: usize, tr: Translate) -> Span {
        let choice = self
            .row(index)
            .and_then(|row| row.choice(self.board, self, choice));
        let mut size = match choice {
            Some(Label::Id(id)) => return text(tr, label(id)),
            Some(Label::Text(text)) => return Span::new(text),
            Some(Label::Points(size)) => size,
            None => return Span::new(b""),
        };
        self.points = *b"    pt";
        let mut at = 3;
        loop {
            at -= 1;
            self.points[at] = b'0' + size % 10;
            size /= 10;
            if size == 0 {
                return Span::new(&self.points[at..]);
            }
        }
    }
    pub fn set(&self, index: usize, value: i32, text: &[u8]) {
        if let Some(row) = self.row(index) {
            row.write(self.board, self, &mut Web(record()), value as u8, text);
        }
    }
}

/// The page with synthetic fonts for test/settings_table/Web.cpp.
#[cfg(feature = "app-test")]
mod host {
    use super::*;
    use core::ffi::c_void;
    extern "C" {
        fn xp_test_label(id: u16) -> *const c_char;
    }
    fn tr(id: u16) -> *const c_char {
        unsafe { xp_test_label(id) }
    }
    unsafe fn rows<'a>(p: *mut c_void) -> &'a mut Rows {
        &mut *p.cast()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_web_settings_new() -> *mut c_void {
        let rows = super::super::alloc::boxed::Box::new(Rows::new(Folders::scan().unwrap()));
        super::super::alloc::boxed::Box::into_raw(rows).cast()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_web_settings_delete(p: *mut c_void) {
        drop(super::super::alloc::boxed::Box::from_raw(p.cast::<Rows>()));
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_web_settings_fonts(
        p: *mut c_void,
        names: *const *const c_char,
        count: usize,
        sizes: &[u32; 8],
    ) -> usize {
        let names = core::slice::from_raw_parts(names, count);
        rows(p).fonts(names.iter().map(|&n| CStr::from_ptr(n)), *sizes)
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_web_setting(
        p: *mut c_void,
        i: usize,
        read: bool,
        out: *mut Setting,
    ) {
        rows(p).describe(i, read, tr, &mut *out);
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_web_option(p: *mut c_void, i: usize, j: usize) -> Span {
        rows(p).option(i, j, tr)
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_web_set(p: *mut c_void, i: usize, value: i32, text: Span) {
        rows(p).set(i, value, text.bytes());
    }
}
