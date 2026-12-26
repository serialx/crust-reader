//! The reader and Home use /.crosspoint plus a native hash. A native
//! caller can also supply a longer cache root.
#![forbid(unsafe_code)]

extern crate alloc;
use alloc::vec::Vec;

const INLINE: usize =
    b"/.crosspoint".len() + xp_core::book::cache_key::MAX_LEN + b"/thumb_-2147483648.bmp\0".len();

pub(super) struct Path {
    inline: [u8; INLINE],
    long: Vec<u8>,
}

impl Path {
    pub(super) fn new() -> Self {
        Self {
            inline: [0; INLINE],
            long: Vec::new(),
        }
    }

    fn join(&mut self, cache: &[u8], suffix: &[u8]) -> Option<&[u8]> {
        let len = cache.len().checked_add(suffix.len())?;
        let bytes = if len <= INLINE {
            &mut self.inline[..len]
        } else {
            self.long.clear();
            self.long.try_reserve_exact(len).ok()?;
            self.long.resize(len, 0);
            &mut self.long[..]
        };
        let (root, tail) = bytes.split_at_mut(cache.len());
        root.copy_from_slice(cache);
        tail.copy_from_slice(suffix);
        Some(bytes)
    }

    pub(super) fn image(&mut self, cache: &[u8], thumb: bool, height: i32) -> Option<&[u8]> {
        if !thumb {
            return self.join(cache, b"/cover.bmp\0");
        }
        let mut suffix = [0; 7 + 11 + 5];
        let mut at = suffix.len() - 5;
        suffix[at..].copy_from_slice(b".bmp\0");
        let mut n = height.unsigned_abs();
        loop {
            at -= 1;
            suffix[at] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        if height < 0 {
            at -= 1;
            suffix[at] = b'-';
        }
        suffix[at - 7..at].copy_from_slice(b"/thumb_");
        self.join(cache, &suffix[at - 7..])
    }
}

pub(crate) fn progress(
    cache: &[u8],
    read: impl FnOnce(&[u8], &mut [u8; 4]) -> bool,
) -> Option<u32> {
    let mut path = Path::new();
    let mut bytes = [0; 4];
    read(path.join(cache, b"/progress.bin\0")?, &mut bytes).then_some(u32::from_le_bytes(bytes))
}
