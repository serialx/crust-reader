//! ESP-IDF nvs_flash/private_include/nvs_constants.h and src/nvs_types.hpp.
//! All offsets are relative to this partition. No packed or unaligned loads.
use crate::{Error, Result};

pub const SECTOR: u32 = 4096;
pub const SLOTS: usize = 126;
pub const ACTIVE: u32 = 0xffff_fffe;
pub const FULL: u32 = 0xffff_fffc;
pub const FREEING: u32 = 0xffff_fff8;
pub const FREE: u32 = u32::MAX;

pub const EMPTY: u8 = 3;
pub const WRITTEN: u8 = 2;
pub const ERASED: u8 = 0;

pub const U8: u8 = 0x01;
pub const U32: u8 = 0x04;
pub const I64: u8 = 0x18;
pub const STRING: u8 = 0x21;
pub const LEGACY: u8 = 0x41;
pub const DATA: u8 = 0x42;
pub const INDEX: u8 = 0x48;

pub type Row = [u8; 32];

pub fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

// esp_rom_crc32_le(0xffffffff, ...). IDF complements the input and output.
pub fn extend(crc: u32, bytes: &[u8]) -> u32 {
    let mut state = !crc;
    for &byte in bytes {
        state ^= byte as u32;
        for _ in 0..8 {
            state = (state >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(state & 1));
        }
    }
    !state
}

pub fn crc(bytes: &[u8]) -> u32 {
    extend(u32::MAX, bytes)
}

#[derive(Clone, Copy)]
pub struct Page {
    pub base: u32,
    pub state: u32,
    pub seq: u32,
    pub bits: Row,
    pub end: usize,
}

impl Page {
    pub const BLANK: Self = Self {
        base: 0,
        state: FREE,
        seq: 0,
        bits: [0xff; 32],
        end: 0,
    };

    pub fn parse(base: u32, header: Row, bits: Row) -> Result<Self> {
        let state = word(&header);
        if !matches!(state, ACTIVE | FULL | FREEING) || crc(&header[4..28]) != word(&header[28..]) {
            // IDF also recycles a corrupt header only when it needs space.
            return Ok(Self {
                base,
                ..Self::BLANK
            });
        }
        if header[8] < 0xfe {
            return Err(Error::Version);
        }
        let mut page = Self {
            base,
            state,
            seq: word(&header[4..]),
            bits,
            end: 0,
        };
        page.end = (0..SLOTS)
            .rfind(|&i| page.status(i) != EMPTY)
            .map_or(0, |i| i + 1);
        Ok(page)
    }

    pub fn header(seq: u32) -> Row {
        let mut row = [0xff; 32];
        row[..4].copy_from_slice(&ACTIVE.to_le_bytes());
        row[4..8].copy_from_slice(&seq.to_le_bytes());
        row[8] = 0xfe;
        let sum = crc(&row[4..28]);
        row[28..].copy_from_slice(&sum.to_le_bytes());
        row
    }

    pub fn address(&self, i: usize) -> u32 {
        self.base + 64 + i as u32 * 32
    }

    pub fn status(&self, i: usize) -> u8 {
        (self.bits[i / 4] >> (i % 4 * 2)) & 3
    }

    pub fn used(&self) -> usize {
        (0..self.end).filter(|&i| self.status(i) == WRITTEN).count()
    }
}

#[derive(Clone, Copy)]
pub struct Item(pub Row);

impl Item {
    pub fn new(ns: u8, key: &[u8], kind: u8, chunk: u8, bytes: &[u8]) -> Result<Self> {
        if key.is_empty() || key.len() > 15 || key.contains(&0) {
            return Err(Error::Length);
        }
        let mut item = Self([0xff; 32]);
        let row = &mut item.0;
        row[..4].copy_from_slice(&[ns, kind, 1, chunk]);
        row[8..24].fill(0);
        row[8..8 + key.len()].copy_from_slice(key);
        if let Some(width) = width(kind) {
            if width != bytes.len() {
                return Err(Error::Length);
            }
            row[24..24 + width].copy_from_slice(bytes);
        } else {
            if bytes.len() > 4000 {
                return Err(Error::Length);
            }
            row[2] += bytes.len().div_ceil(32) as u8;
            row[24..26].copy_from_slice(&(bytes.len() as u16).to_le_bytes());
            row[28..].copy_from_slice(&crc(bytes).to_le_bytes());
        }
        let sum = item.checksum();
        item.0[4..8].copy_from_slice(&sum.to_le_bytes());
        Ok(item)
    }

    pub fn ns(&self) -> u8 {
        self.0[0]
    }
    pub fn kind(&self) -> u8 {
        self.0[1]
    }
    pub fn span(&self) -> usize {
        self.0[2] as usize
    }
    pub fn chunk(&self) -> u8 {
        self.0[3]
    }
    pub fn key(&self) -> &[u8] {
        let key = &self.0[8..24];
        &key[..key.iter().position(|&c| c == 0).unwrap_or(16)]
    }

    pub fn len(&self) -> usize {
        if self.kind() == INDEX {
            return word(&self.0[24..]) as usize;
        }
        width(self.kind()).unwrap_or_else(|| u16::from_le_bytes([self.0[24], self.0[25]]) as usize)
    }

    pub fn checksum(&self) -> u32 {
        extend(crc(&self.0[..4]), &self.0[8..])
    }

    pub fn valid_at(&self, i: usize) -> bool {
        if word(&self.0[4..]) != self.checksum()
            || self.key().len() == 16
            || self.span() == 0
            || i + self.span() > SLOTS
        {
            return false;
        }
        match self.kind() {
            STRING | LEGACY | DATA => self.span() == 1 + self.len().div_ceil(32),
            INDEX => {
                self.span() == 1
                    && self.chunk() == 255
                    && matches!(self.0[29], 0 | 128)
                    && self.0[28] <= 127
            }
            kind if width(kind).is_some() => self.span() == 1,
            // An unknown, checksum-valid item remains opaque. Preserve every
            // row of its bounded span, including when moving the page.
            _ => true,
        }
    }
}

pub fn width(kind: u8) -> Option<usize> {
    match kind {
        U8 | 0x11 => Some(1),
        2 | 0x12 => Some(2),
        U32 | 0x14 => Some(4),
        8 | I64 | INDEX => Some(8),
        _ => None,
    }
}
