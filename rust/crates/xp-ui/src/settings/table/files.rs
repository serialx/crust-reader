#![forbid(unsafe_code)]
//! Rows whose choices come from the card, and the values of the web page.
use super::{
    record::{at, Record},
    Board, Kind, Row,
};
use xp_core::i18n::ids::{STR_NONE_OPT, STR_NOTO_SANS};

/// What was found on the card, sampled once for one request.
pub trait Files {
    fn families(&self) -> usize;
    fn family(&self, index: usize) -> &[u8];
    /// One bit for each point size of the selected family.
    fn sizes(&self) -> &[u32; 8];
    fn dictionaries(&self) -> usize;
    fn dictionary(&self, index: usize) -> &[u8];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label<'a> {
    Id(u16),
    Text(&'a [u8]),
    /// A size, shown as "12 pt" in every language.
    Points(u8),
}

const FAMILY_BYTES: u8 = 32;
const DICTIONARY_BYTES: u8 = 128;

fn points(sizes: &[u32; 8]) -> impl Iterator<Item = u8> + '_ {
    (0..=u8::MAX).filter(|&n| sizes[usize::from(n / 32)] >> (n % 32) & 1 != 0)
}
/// The index of the nearest size. The smaller size wins a tie.
fn nearest(sizes: &[u32; 8], size: u8) -> u8 {
    points(sizes)
        .enumerate()
        .min_by_key(|(_, n)| n.abs_diff(size))
        .map_or(0, |(i, _)| i as u8)
}

impl Row {
    pub fn choices(&self, board: Board, files: &impl Files) -> usize {
        match self.kind {
            Kind::Family => 1 + files.families(),
            Kind::Size => points(files.sizes()).count(),
            Kind::Dictionary => 1 + files.dictionaries(),
            _ => self.count(board).into(),
        }
    }
    pub fn choice<'a>(
        &self,
        board: Board,
        files: &'a impl Files,
        index: usize,
    ) -> Option<Label<'a>> {
        match (self.kind, index) {
            (Kind::Family, 0) => Some(Label::Id(STR_NOTO_SANS)),
            (Kind::Family, _) => {
                (index <= files.families()).then(|| Label::Text(files.family(index - 1)))
            }
            (Kind::Size, _) => points(files.sizes()).nth(index).map(Label::Points),
            (Kind::Dictionary, 0) => Some(Label::Id(STR_NONE_OPT)),
            (Kind::Dictionary, _) => {
                (index <= files.dictionaries()).then(|| Label::Text(files.dictionary(index - 1)))
            }
            _ => self.label(board, index).map(Label::Id),
        }
    }
    /// The number of the web page for the live value.
    pub fn read(&self, board: Board, files: &impl Files, record: Record) -> u8 {
        match self.kind {
            Kind::Family if files.families() != 0 => {
                let name = record.text(at::sdFontFamilyName, FAMILY_BYTES);
                // An unknown family falls back to the built-in one.
                let found =
                    (0..files.families()).find(|&i| !name.is_empty() && files.family(i) == name);
                found.map_or(0, |i| (i + 1) as u8)
            }
            Kind::Size => nearest(files.sizes(), record.get(self.at)),
            Kind::Dictionary => {
                let name = record.text(self.at, DICTIONARY_BYTES);
                (0..files.dictionaries())
                    .find(|&i| files.dictionary(i) == name)
                    .map_or(0, |i| (i + 1) as u8)
            }
            _ => self.value(board, record),
        }
    }
    /// Apply a value of the web page. The caller has checked its range.
    pub fn write(&self, board: Board, files: &impl Files, record: Record, value: u8, text: &[u8]) {
        let index = usize::from(value);
        match self.kind {
            Kind::Text(capacity) => record.put_text(self.at, capacity, text),
            Kind::Family if files.families() != 0 => {
                if index == 0 {
                    record.set(self.at, 0);
                    record.set(at::sdFontFamilyName, 0);
                } else if index <= files.families() {
                    let name = files.family(index - 1);
                    record.put_text(at::sdFontFamilyName, FAMILY_BYTES, name);
                }
            }
            Kind::Size => {
                if let Some(size) = points(files.sizes()).nth(index) {
                    record.set(self.at, size);
                }
            }
            Kind::Dictionary => {
                if index == 0 || index > files.dictionaries() {
                    record.set(self.at, 0);
                } else {
                    record.put_text(self.at, DICTIONARY_BYTES, files.dictionary(index - 1));
                }
            }
            Kind::SyncText(_) | Kind::SyncChoice(_) => {}
            _ => record.set(self.at, self.store(board, value)),
        }
    }
}
