#![forbid(unsafe_code)]
//! The protection index uses the SDK's path hash, different from ZipFile's.
use super::{name::hash, platform::File};
use alloc::vec::Vec;
extern crate alloc;

pub(super) struct Entry {
    name: u64,
    pub compressed: u32,
    pub size: u32,
    local: u32,
    pub method: u16,
}

pub(super) struct Directory(Vec<Entry>);

fn word(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn dword(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn central(file: &File, size: u64) -> Option<(usize, u64)> {
    if size < 22 {
        return None;
    }
    for limit in [4096, 65535 + 22] {
        let length = size.min(limit) as usize;
        let mut tail = super::buffer(length)?;
        file.read(size - length as u64, &mut tail)?;
        if let Some(end) = tail.windows(22).rev().find(|w| dword(w) == 0x06054b50) {
            return Some((word(&end[10..]) as usize, dword(&end[16..]) as u64));
        }
        if size == length as u64 {
            break;
        }
    }
    None
}

impl Directory {
    pub fn scan(file: &File) -> Option<Self> {
        let size = file.size();
        let (count, mut offset) = central(file, size)?;
        if count as u64 > size.checked_sub(offset)? / 46 {
            return None;
        }
        let mut entries = Vec::new();
        entries.try_reserve_exact(count).ok()?;
        let mut header = [0; 46];
        let mut name = [0; 512];
        for _ in 0..count {
            file.read(offset, &mut header)?;
            if dword(&header) != 0x02014b50 {
                return None;
            }
            let n = word(&header[28..]) as usize;
            if (1..512).contains(&n) {
                let bytes = &mut name[..n];
                file.read(offset + 46, bytes)?;
                entries.push(Entry {
                    name: hash(bytes),
                    method: word(&header[10..]),
                    compressed: dword(&header[20..]),
                    size: dword(&header[24..]),
                    local: dword(&header[42..]),
                });
            }
            offset += 46 + n as u64 + word(&header[30..]) as u64 + word(&header[32..]) as u64;
        }
        // The SDK uses insertion order for equal names within a small ZIP.
        // Reuse the iterative record sort for larger indexes to bound stack.
        if entries.len() <= 16 {
            for mut i in 1..entries.len() {
                while i > 0 && entries[i].name < entries[i - 1].name {
                    entries.swap(i, i - 1);
                    i -= 1;
                }
            }
        } else {
            crate::library::builder::sort_by(&mut entries, |a, b| a.name.cmp(&b.name));
        }
        Some(Self(entries))
    }

    pub fn find(&self, name: u64) -> Option<&Entry> {
        self.0
            .get(self.0.partition_point(|e| e.name < name))
            .filter(|e| e.name == name)
    }
}

impl Entry {
    pub fn offset(&self, file: &File) -> Option<u64> {
        let mut header = [0; 30];
        file.read(self.local as u64, &mut header)?;
        if dword(&header) != 0x04034b50 {
            return None;
        }
        // ZipScan adds the local lengths as unsigned 32-bit values.
        Some(
            self.local
                .wrapping_add(30 + u32::from(word(&header[26..])) + u32::from(word(&header[28..])))
                as u64,
        )
    }
}
