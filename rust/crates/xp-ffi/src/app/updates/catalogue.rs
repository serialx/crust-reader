#![forbid(unsafe_code)]
//! The manifest reader and the view share these banks. Only the loop
//! resizes them. Status and rendering take the canvas resource guard.

use super::bank::{Bank, Heap};
use super::{
    font,
    manifest::{Family, File},
};
use core::ffi::CStr;

const _: () = assert!(size_of::<Family>() == 28 && size_of::<File>() == 12);

// The declaration order is also the release order at screen exit.
// A failed load gives the memory back in a different order (clear).

pub(super) struct Catalogue {
    pub indices: Bank<u32>,
    pub groups: Bank<u32>,
    pub files: Bank<u8>,
    pub families: Bank<Family>,
    pub strings: Bank<u8>,
}

impl Default for Catalogue {
    fn default() -> Self {
        Self {
            indices: Bank::new_in(Heap),
            groups: Bank::new_in(Heap),
            files: Bank::new_in(Heap),
            families: Bank::new_in(Heap),
            strings: Bank::new_in(Heap),
        }
    }
}
impl Catalogue {
    pub fn clear(&mut self) {
        self.indices = Bank::new_in(Heap);
        self.families = Bank::new_in(Heap);
        self.groups = Bank::new_in(Heap);
        self.files = Bank::new_in(Heap);
        self.strings = Bank::new_in(Heap);
    }

    pub fn allocate(&mut self, bytes: usize, files: usize, groups: usize, families: usize) -> bool {
        // Both nothrow requests happen even if the first fails. The old
        // zero-element new[] also requested one byte from malloc on C3.
        let strings_ok = self.strings.try_reserve_exact(bytes).is_ok();
        let file_bytes = files.saturating_mul(size_of::<File>()).max(1);
        let files_ok = self.files.try_reserve_exact(file_bytes).is_ok();
        if !strings_ok || !files_ok {
            return false;
        }
        self.strings.resize(bytes, 0);
        self.files.resize(file_bytes, 0);
        // As with the former vector growth these five banks (including
        // the two row banks) use the fatal allocation path.
        self.groups.reserve_exact(groups);
        self.groups.resize(groups, 0);
        self.families.reserve_exact(families);
        self.families.resize(families, Family::default());
        self.indices.reserve_exact(families);
        true
    }

    pub fn name(&self, offset: u32) -> &CStr {
        self.strings
            .get(offset as usize..)
            .and_then(|s| CStr::from_bytes_until_nul(s).ok())
            .unwrap_or(c"")
    }

    pub fn filter(&mut self, group: i32) {
        self.indices.clear();
        for (i, f) in self.families.iter().enumerate() {
            if group <= 0 || f.mask & 1u32.checked_shl((group - 1) as u32).unwrap_or(0) != 0 {
                self.indices.push(i as u32);
            }
        }
    }
    pub fn visible(&self, row: usize) -> i32 {
        self.indices.get(row).map_or(-1, |i| *i as i32)
    }
    pub fn listed(&self) -> impl Iterator<Item = &Family> {
        self.indices.iter().map(|i| &self.families[*i as usize])
    }
    pub fn missing(&self) -> bool {
        self.listed().any(|f| !f.installed)
    }
    pub fn newer(&self) -> bool {
        self.listed().any(|f| f.update)
    }
    pub fn download_all(&self, row: i32) -> bool {
        row == 0 && self.missing()
    }
    pub fn update_all(&self, row: i32) -> bool {
        row == i32::from(self.missing()) && self.newer()
    }
    fn special(&self) -> i32 {
        i32::from(self.missing()) + i32::from(self.newer())
    }
    pub fn index(&self, row: i32) -> i32 {
        self.visible(row.wrapping_sub(self.special()) as usize)
    }
    pub fn rows(&self, phase: u8) -> i32 {
        match phase {
            font::GROUPS => self.groups.len() as i32 + 1,
            font::FAMILIES => self.indices.len() as i32 + self.special(),
            _ => 0,
        }
    }
}

// Files are tightly packed, even for inputs with no files. Keep the
// native three-word representation without requiring an aligned byte slice.
impl File {
    pub fn store(self, bytes: &mut [u8], i: usize) {
        let chunk = &mut bytes[i * 12..][..12];
        chunk[0..4].copy_from_slice(&self.name.to_ne_bytes());
        chunk[4..8].copy_from_slice(&self.size.to_ne_bytes());
        chunk[8..12].copy_from_slice(&self.crc.to_ne_bytes());
    }
    pub fn read(bytes: &[u8], i: u32) -> Self {
        let b = &bytes[i as usize * 12..][..12];
        let word = |at: usize| u32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        Self {
            name: word(0),
            size: word(4),
            crc: word(8),
        }
    }
}
