#![forbid(unsafe_code)]
//! Sleep artwork selection. The painter decides whether a path actually drew.
//! A missing overlay leaves the plain-cover retry to the admitted cover owner.
extern crate alloc;
use alloc::vec::Vec;
use core::{ffi::CStr, num::NonZeroU16};

#[path = "sleep_cycle.rs"]
mod sleep_cycle;
pub use sleep_cycle::Cycle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Standard,
    Overlay,
}

/// A handle closes on drop. next() returns an independent handle which may
/// outlive the directory. get_name writes a terminated name into the loan.
pub trait File: Sized {
    fn is_directory(&self) -> bool;
    fn next(&mut self) -> Option<Self>;
    fn get_name(&self, name: &mut [u8]);
    fn parse_bitmap(&mut self) -> bool;
    fn seek_start(&mut self) -> bool;
    fn read(&mut self, bytes: &mut [u8]) -> usize;
}

pub trait Files {
    type File: File;
    fn open(&self, path: &CStr) -> Option<Self::File>;
    /// Fallible, zero-filled, exact-length temporary storage.
    fn scratch(&self, bytes: usize) -> Option<Vec<u8>>;
    fn random(&self, upper: u32) -> u32;
    fn cycle(&self, kind: Kind) -> Cycle;
    /// Publish to APP_STATE then save synchronously, even after the earlier
    /// sleep-entry save. A write error does not roll back the in-memory cycle.
    fn save(&self, kind: Kind, cycle: Cycle);
    fn delay_ms(&self, ms: u32);
}

fn filename(name: &[u8]) -> &[u8] {
    CStr::from_bytes_until_nul(name).map_or(&[], CStr::to_bytes)
}

pub fn png(name: &[u8]) -> bool {
    name.last_chunk::<4>()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(b".png"))
}

fn candidate<F: File>(dir: &mut F, kind: Kind, name: &mut [u8]) -> Option<F> {
    let mut entry = dir.next()?;
    loop {
        if !entry.is_directory() {
            entry.get_name(name);
            let bytes = filename(name);
            if !bytes.starts_with(b".")
                && (bytes
                    .last_chunk::<4>()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(b".bmp"))
                    || kind == Kind::Overlay && png(bytes))
            {
                return Some(entry);
            }
        }
        // HalFile move assignment opens the successor before closing a skip.
        entry = dir.next()?;
    }
}

fn valid(file: &mut impl File, name: &[u8]) -> bool {
    if !png(filename(name)) {
        return file.parse_bitmap();
    }
    let mut header = [0; 29];
    file.seek_start()
        && file.read(&mut header) == header.len()
        && xp_core::png::sleep_header(&header)
}

struct Directory {
    path: &'static CStr,
    count: u16,
}

impl Directory {
    fn open<H: Files>(&self, host: &H) -> Option<H::File> {
        host.open(self.path).filter(File::is_directory)
    }

    fn at<H: Files>(&self, host: &H, kind: Kind, index: u16, name: &mut [u8]) -> Option<H::File> {
        let mut dir = self.open(host)?;
        for _ in 0..index {
            candidate(&mut dir, kind, name)?;
        }
        candidate(&mut dir, kind, name)
    }
}

fn validate<H: Files>(
    host: &H,
    dirs: &[Directory; 2],
    kind: Kind,
    name: &mut [u8],
    rejected: usize,
    total: u16,
) -> Option<Vec<u8>> {
    let mut bits = host.scratch(usize::from(total).div_ceil(8))?;
    let mut index = 0;
    for directory in dirs.iter().filter(|d| d.count != 0) {
        let mut dir = directory.open(host)?;
        for _ in 0..directory.count {
            let mut file = candidate(&mut dir, kind, name)?;
            if index != rejected && valid(&mut file, name) {
                bits[index / 8] |= 1 << (index % 8);
            }
            index += 1;
        }
    }
    Some(bits)
}

// Keep a deferred last image on failure, including a directory that changed
// since the count pass. Only a different image commits the tentative cycle.
#[inline(never)]
fn select<H: Files>(host: &H, kind: Kind, paths: &[&'static CStr; 2]) -> Option<Vec<u8>> {
    let mut name = host.scratch(256)?;
    let mut dirs = paths.map(|path| Directory { path, count: 0 });
    let mut total = 0u16;
    for directory in &mut dirs {
        let Some(mut dir) = directory.open(host) else {
            continue;
        };
        while total < u16::MAX && candidate(&mut dir, kind, &mut name).is_some() {
            directory.count += 1;
            total += 1;
        }
    }
    let files = NonZeroU16::new(total)?;
    let mut selected = Vec::new();

    let mut cycle = host.cycle(kind);
    let last = (cycle.count as u16 == total).then_some(cycle.state as u16);
    let mut bits: Option<Vec<u8>> = None;
    let mut wrapped = false;
    let mut random = |upper| host.random(upper);
    for attempt in 0..total {
        if attempt != 0 {
            wrapped |= cycle.wrap();
        }
        let index = cycle.next(files, &mut random);
        let i = usize::from(index);
        if bits
            .as_ref()
            .is_some_and(|map| map[i / 8] & (1 << (i % 8)) == 0)
        {
            continue;
        }
        let (directory, local) = if index < dirs[0].count {
            (&dirs[0], index)
        } else {
            (&dirs[1], index - dirs[0].count)
        };
        let Some(mut file) = directory.at(host, kind, local, &mut name) else {
            break;
        };
        if bits.is_none() && !valid(&mut file, &name) {
            drop(file);
            bits = validate(host, &dirs, kind, &mut name, i, total);
            if bits.is_none() {
                break;
            }
            continue;
        }
        let deferred = !selected.is_empty();
        let prefix = directory.path.to_bytes();
        let suffix = filename(&name);
        let len = prefix.len() + 1 + suffix.len() + 1;
        if selected
            .try_reserve_exact(len.saturating_sub(selected.len()))
            .is_err()
        {
            break;
        }
        selected.clear();
        selected.extend_from_slice(prefix);
        selected.push(b'/');
        selected.extend_from_slice(suffix);
        selected.push(0);
        if Some(index) != last {
            if wrapped || deferred {
                cycle.restart(wrapped, &mut random);
            }
            host.save(kind, cycle);
            break;
        }
    }
    (!selected.is_empty()).then_some(selected)
}

pub fn paint(host: &impl Files, kind: Kind, mut draw: impl FnMut(&CStr) -> bool) -> bool {
    let paths = match kind {
        Kind::Standard => {
            if draw(c"/sleep.bmp") {
                return true;
            }
            &[c"/.sleep", c"/sleep"]
        }
        Kind::Overlay => {
            if draw(c"/sleep-overlay.bmp") || draw(c"/sleep-overlay.png") {
                return true;
            }
            &[c"/.sleep-overlay", c"/sleep-overlay"]
        }
    };
    let Some(selected) = select(host, kind, paths) else {
        return false;
    };
    let Ok(path) = CStr::from_bytes_with_nul(&selected) else {
        return false;
    };
    if kind == Kind::Standard {
        host.delay_ms(100);
    }
    draw(path)
}
