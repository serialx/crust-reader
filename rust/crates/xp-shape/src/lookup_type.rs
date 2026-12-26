#![forbid(unsafe_code)]
//! Lookup types and flags, and the subtable an Extension lookup wraps.

use crate::table::Table;
use core::ops::{Index, IndexMut};

/// GSUB or GPOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LayoutTable {
    Gsub,
    Gpos,
}
pub use LayoutTable::{Gpos, Gsub};

pub const LAYOUT_TABLES: [LayoutTable; 2] = [Gsub, Gpos];

/// One value for GSUB and one for GPOS.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PerTable<T> {
    pub gsub: T,
    pub gpos: T,
}

impl<T> Index<LayoutTable> for PerTable<T> {
    type Output = T;
    fn index(&self, table: LayoutTable) -> &T {
        match table {
            Gsub => &self.gsub,
            Gpos => &self.gpos,
        }
    }
}

impl<T> IndexMut<LayoutTable> for PerTable<T> {
    fn index_mut(&mut self, table: LayoutTable) -> &mut T {
        match table {
            Gsub => &mut self.gsub,
            Gpos => &mut self.gpos,
        }
    }
}

pub mod gsub {
    pub const SINGLE: u16 = 1;
    pub const MULTIPLE: u16 = 2;
    pub const ALTERNATE: u16 = 3;
    pub const LIGATURE: u16 = 4;
    pub const CONTEXT: u16 = 5;
    pub const CHAIN: u16 = 6;
    pub const EXTENSION: u16 = 7;
    pub const REVERSE_CHAIN: u16 = 8;
}

pub mod gpos {
    pub const SINGLE: u16 = 1;
    pub const PAIR: u16 = 2;
    pub const CURSIVE: u16 = 3;
    pub const MARK_BASE: u16 = 4;
    pub const MARK_LIG: u16 = 5;
    pub const MARK_MARK: u16 = 6;
    pub const CONTEXT: u16 = 7;
    pub const CHAIN: u16 = 8;
    pub const EXTENSION: u16 = 9;
}

/// LookupFlag bits.
pub mod lookup_flag {
    pub const RIGHT_TO_LEFT: u32 = 0x0001;
    /// Ignore base glyphs, ligatures, marks.
    pub const IGNORE_FLAGS: u32 = 0x000E;
    pub const IGNORE_MARKS: u32 = 0x0008;
    pub const USE_MARK_FILTERING_SET: u32 = 0x0010;
    pub const MARK_ATTACHMENT_TYPE: u32 = 0xFF00;
}

pub const fn extension_type(table: LayoutTable) -> u16 {
    match table {
        Gsub => gsub::EXTENSION,
        Gpos => gpos::EXTENSION,
    }
}

/// Resolves an Extension subtable to the one it wraps (type and table).
pub fn resolve_extension<'a>(
    table: LayoutTable,
    kind: u16,
    subtable: Table<'a>,
) -> (u16, Table<'a>) {
    let extension = extension_type(table);
    if kind != extension {
        return (kind, subtable);
    }
    if subtable.u16(0) != 1 {
        return (kind, Table::EMPTY);
    }
    let kind = subtable.u16(2);
    if kind == extension {
        return (kind, Table::EMPTY);
    }
    (kind, subtable.offset32(4))
}
