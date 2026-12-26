// SAFETY(unsafe_code): Initialize the raw inflater and history directly in their single heap allocation.
//! Raw deflate with the same pending-window drain and chunk boundaries as
//! MinizCompat. The state and 32 KiB history share one fallible allocation.
extern crate alloc;
use super::{
    name,
    platform::{self, File},
    Book, Error, CHUNK,
};
use alloc::boxed::Box;
use xp_core::inflate::InflateState;

struct Window {
    state: InflateState,
    history: [u8; 32768],
}
pub(super) struct Inflater {
    window: Box<Window>,
    cursor: usize,
    pending: usize,
    done: bool,
}

impl Inflater {
    pub fn new() -> Option<Self> {
        // SAFETY: the allocator returns aligned, uninitialized Window storage.
        // Initialize both fields in place, without a task-stack copy.
        let window = unsafe {
            crate::app::stable_owner::allocate(|p: *mut Window| {
                InflateState::init_in_place(&raw mut (*p).state, false);
                (&raw mut (*p).history).write_bytes(0, 1);
            })
        }?;
        Some(Self {
            window,
            cursor: 0,
            pending: 0,
            done: false,
        })
    }

    pub fn feed(
        &mut self,
        mut input: &[u8],
        output: &mut [u8],
        mut send: impl FnMut(&[u8]) -> Result<(), Error>,
        error: Error,
    ) -> Result<bool, Error> {
        loop {
            let mut written = 0;
            let mut failed = false;
            loop {
                let draining = self.pending != 0;
                if !draining {
                    let (status, used, produced) = self.window.state.step(
                        input,
                        true,
                        &mut self.window.history,
                        self.cursor,
                        true,
                    );
                    input = input.get(used..).ok_or(error)?;
                    self.pending = produced;
                    self.done = status == 1;
                    failed = status < 0
                        || (!self.done && produced == 0 && used == 0 && !input.is_empty());
                    if !failed && !self.done && produced == 0 && used == 0 {
                        break;
                    }
                }
                let count = self.pending.min(output.len() - written);
                let data = self
                    .window
                    .history
                    .get(self.cursor..)
                    .and_then(|s| s.get(..count))
                    .ok_or(error)?;
                output[written..written + count].copy_from_slice(data);
                self.cursor = (self.cursor + count) & 32767;
                self.pending -= count;
                written += count;
                if draining || failed || self.done || input.is_empty() || written == output.len() {
                    break;
                }
            }
            if written > 0 {
                send(&output[..written])?
            }
            if failed {
                return Err(error);
            }
            if self.done && self.pending == 0 {
                return Ok(true);
            }
            if input.is_empty() && written < output.len() {
                return Ok(false);
            }
        }
    }
}

impl Book {
    pub(super) fn read(
        &self,
        file: &File,
        path: &[u8],
        mut send: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), Error> {
        let wide = self.manifest.wide;
        if self.key.length != if wide { 32 } else { 16 } {
            return Err(Error::Key);
        }
        let hash = name::hash(path);
        let entry = self.directory.find(hash).ok_or(Error::Missing)?;
        if entry.compressed < 32 || entry.compressed % 16 != 0 {
            return Err(Error::Shape);
        }
        let mut offset = entry.offset(file).ok_or(Error::Offset)?;
        let mut iv = [0; 16];
        file.read(offset, &mut iv).ok_or(Error::Iv)?;
        offset += 16;
        let mut left = entry.compressed as usize - 16;
        let mut inflater = if self.manifest.stored.binary_search(&hash).is_ok() {
            None
        } else {
            Some(Inflater::new().ok_or(Error::Setup)?)
        };
        let mut buf = super::buffer(CHUNK * 4).ok_or(Error::Stream)?;
        let (cipher, rest) = buf.split_at_mut(CHUNK);
        let (plain, output) = rest.split_at_mut(CHUNK);
        let mut emit = |data: &[u8]| {
            if send(data) {
                Ok(())
            } else {
                Err(Error::Inflate)
            }
        };
        while left > 0 {
            let n = left.min(CHUNK);
            let cipher = &mut cipher[..n];
            file.read(offset, cipher).ok_or(Error::Read)?;
            let plain = &mut plain[..n];
            if !platform::decrypt(&self.key.bytes, wide, &iv, cipher, plain) {
                return Err(Error::Decrypt);
            }
            // Both sizes are multiples of 16, including the final short chunk.
            iv.copy_from_slice(&cipher[n - 16..]);
            left -= n;
            offset += n as u64;
            let mut len = n;
            if left == 0 {
                let pad = plain[n - 1] as usize;
                if (1..=16).contains(&pad)
                    && (wide || plain[n - pad..].iter().all(|b| *b as usize == pad))
                {
                    len -= pad;
                }
            }
            if let Some(inflate) = &mut inflater {
                if inflate.feed(&plain[..len], output, &mut emit, Error::Inflate)? {
                    return Ok(());
                }
            } else if len > 0 && emit(&plain[..len]).is_err() {
                return Err(Error::Sink);
            }
        }
        if let Some(inflate) = &mut inflater {
            if !inflate.feed(b"Z", output, &mut emit, Error::Inflate)? {
                return Err(Error::Inflate);
            }
        }
        Ok(())
    }
}
