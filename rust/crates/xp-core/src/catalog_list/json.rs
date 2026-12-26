#![forbid(unsafe_code)]
//! CatalogList/JsonListParser. Each pass can supply a different set of six
//! paths for compatibility filtering, ranking, display or Details.
use super::*;
use crate::json::reader::Kind;
use crate::opds::json::sax::{Events, Sax, DEPTH};

#[derive(Default)]
pub struct Row {
    pub fields: [Vec<u8>; 6],
    pub files: Vec<Vec<u8>>,
}

pub struct Paths<'a> {
    pub items: &'a [u8],
    pub fields: [&'a [u8]; 6],
    pub files: &'a [u8],
}

enum Frame {
    Object(Vec<u8>),
    Array(i32),
}

impl Frame {
    fn matches(&self, part: &[u8]) -> bool {
        match self {
            Self::Object(key) => key == part,
            Self::Array(index) => {
                // The SDK accepts a decimal prefix, including leading zeroes.
                part[0].is_ascii_digit()
                    && part
                        .iter()
                        .take_while(|c| c.is_ascii_digit())
                        .fold(0isize, |n, b| {
                            n.saturating_mul(10).saturating_add((b - b'0') as isize)
                        }) as i32
                        == *index
            }
        }
    }
}

fn matches(stack: &[Frame], path: &[u8]) -> bool {
    let mut parts = path.split(|&b| b == b'.').filter(|s| !s.is_empty());
    stack
        .iter()
        .all(|frame| parts.next().is_some_and(|part| frame.matches(part)))
        && parts.next().is_none()
}

pub struct List<'a, F> {
    sax: Sax,
    rows: Rows<'a, F>,
}

struct Rows<'a, F> {
    paths: Paths<'a>,
    stack: Vec<Frame>,
    item: Option<usize>,
    row: Row,
    remaining: usize,
    sink: F,
}

impl<'a, F: FnMut(Row) -> Result<(), Error>> List<'a, F> {
    pub fn new(paths: Paths<'a>, budget: usize, sink: F) -> Result<Self, Error> {
        // Sax rejects a deeper opener before calling Events::open.
        let mut stack = Vec::new();
        stack.try_reserve_exact(DEPTH)?;
        Ok(Self {
            sax: Sax::default(),
            rows: Rows {
                paths,
                stack,
                item: None,
                row: Row::default(),
                remaining: budget,
                sink,
            },
        })
    }

    pub fn write(&mut self, input: &[u8]) -> Result<(), Error> {
        self.sax.write(input, &mut self.rows)
    }

    pub fn finish(self) -> Result<(), Error> {
        self.sax.finish()
    }
}

impl<F> Rows<'_, F> {
    fn begin_value(&mut self) {
        if let Some(Frame::Array(index)) = self.stack.last_mut() {
            *index += 1;
        }
    }
}

impl<F: FnMut(Row) -> Result<(), Error>> Events for Rows<'_, F> {
    fn open(&mut self, object: bool) {
        self.begin_value();
        if object && self.item.is_none() {
            if let Some((Frame::Array(_), parents)) = self.stack.split_last() {
                if matches(parents, self.paths.items) {
                    self.item = Some(self.stack.len());
                }
            }
        }
        self.stack.push(if object {
            Frame::Object(Vec::new())
        } else {
            Frame::Array(-1)
        });
    }

    fn close(&mut self, object: bool) -> Result<(), Error> {
        let frame = self.stack.pop().ok_or(Error::Invalid)?;
        if matches!(frame, Frame::Object(_)) != object {
            return Err(Error::Invalid);
        }
        if self.item == Some(self.stack.len()) {
            self.item = None;
            (self.sink)(core::mem::take(&mut self.row))?;
        }
        Ok(())
    }

    fn token(&mut self, kind: Kind, bytes: &[u8]) -> Result<(), Error> {
        if kind == Kind::Key {
            if bytes.len() > 128 {
                return Err(Error::Invalid);
            }
            if let Some(Frame::Object(key)) = self.stack.last_mut() {
                assign(key, bytes, 128)?;
            }
            return Ok(());
        }
        self.begin_value();
        let Some(base) = self.item else { return Ok(()) };
        if !matches!(kind, Kind::String | Kind::Number) {
            return Ok(());
        }
        let path = &self.stack[base..];
        for (field, selector) in self.row.fields.iter_mut().zip(self.paths.fields) {
            if field.is_empty() && matches(path, selector) {
                charge(&mut self.remaining, bytes.len())?;
                assign(field, bytes, bytes.len())?;
            }
        }
        let Some((Frame::Array(_), parents)) = path.split_last() else {
            return Ok(());
        };
        if kind == Kind::String && matches(parents, self.paths.files) {
            if self.row.files.len() >= 64 || bytes.len() > 240 {
                return Err(Error::Invalid);
            }
            charge(&mut self.remaining, bytes.len())?;
            let mut file = Vec::new();
            assign(&mut file, bytes, 240)?;
            self.row.files.try_reserve(1)?;
            self.row.files.push(file);
        }
        Ok(())
    }
}
