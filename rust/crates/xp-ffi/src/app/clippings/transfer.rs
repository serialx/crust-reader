//! Manual and sleep sync share the store, but never hold a lease over HTTP.
extern crate alloc;
use super::super::clippings_wire as wire;
use super::{abi::Text, metadata, storage, with, Record};
use alloc::vec::Vec;
use core::ffi::c_void;

#[path = "client.rs"]
mod client;
use client::Transfer;
pub(in crate::app) use client::Transport;

#[inline(never)]
fn load(path: &[u8]) -> bool {
    with(|s| s.load(path, b"", b"", b"epub")).unwrap_or(false)
}
#[inline(never)]
fn unload() {
    with(|s| s.unload());
}
#[inline(never)]
fn prepare_sync() -> bool {
    with(|s| s.prepare_sync()).unwrap_or(false)
}
#[inline(never)]
fn finish_uploads() -> bool {
    with(|s| s.finish_uploads()).unwrap_or(false)
}
#[inline(never)]
fn next_deletion(offset: &mut u32, id: &mut [u8; 65]) -> bool {
    storage(|s| s.next_deletion(offset, id)).unwrap_or(false)
}
#[inline(never)]
fn finish_deletions() -> bool {
    storage(|s| s.finish_deletions()).unwrap_or(false)
}
#[inline(never)]
fn count() -> usize {
    metadata(|s| s.count()).unwrap_or(0)
}
#[inline(never)]
fn copy_row(index: usize, out: &mut Record) -> bool {
    metadata(|s| s.row(index).copied())
        .flatten()
        .is_some_and(|row| {
            *out = row;
            true
        })
}
#[inline(never)]
fn read_text(index: usize, out: &mut [u8]) -> Option<usize> {
    storage(|s| s.read_into(index, out)).flatten()
}

fn quote_buffer<'a>(
    short: &'a mut [u8; 15],
    owned: &'a mut Vec<u8>,
    n: usize,
) -> Option<&'a mut [u8]> {
    if n <= short.len() {
        return short.get_mut(..n);
    }
    owned.clear();
    // The release string starts with 15 inline bytes and doubles on growth.
    let capacity = owned.capacity().max(short.len());
    if n > capacity {
        owned.try_reserve_exact(n.max(capacity * 2)).ok()?;
    }
    owned.resize(n, 0);
    Some(owned)
}

impl Transfer<'_> {
    fn put(&mut self, row: &Record, text: &[u8], deleted: bool) -> bool {
        let size = wire::upload(self.output(), row, text, deleted);
        size != 0 && wire::ack(self.put_request(size), true)
    }

    // Commit only whole batches. Retry replays any already accepted prefix.
    #[inline(never)]
    fn upload(&mut self, owned: &mut Vec<u8>) -> Option<()> {
        let mut offset = 0;
        let mut row = Record::default();
        loop {
            next_deletion(&mut offset, &mut row.id).then_some(())?;
            if row.id[0] == 0 {
                break;
            }
            self.put(&row, b"", true).then_some(())?;
        }
        finish_deletions().then_some(())?;
        let mut index = 0;
        while index < count() {
            copy_row(index, &mut row).then_some(())?;
            if row.pending != 0 {
                // The native reader also takes a fresh metadata lease for the size.
                let length = metadata(|s| s.row(index).map(|r| r.text_length))??;
                let mut short = [0; 15];
                let text = quote_buffer(&mut short, owned, length.into())?;
                let n = read_text(index, text)?;
                self.put(&row, text.get(..n)?, false).then_some(())?;
            }
            index += 1;
        }
        Some(())
    }

    fn run(&mut self, server: &[u8]) -> bool {
        let (base, http) = xp_core::sync::credentials::base_url(server);
        if !wire::ack(self.probe(base, http), false) {
            self.incompatible();
            return false;
        }
        let mut owned = Vec::new();
        if !prepare_sync() || self.upload(&mut owned).is_none() || !finish_uploads() {
            return false;
        }
        let mut cursor = 0;
        let mut more = true;
        while more {
            if !wire::page(self.page(cursor), &mut cursor, &mut more) {
                return false;
            }
        }
        true
    }
}

/// Reader jobs lend the path, exclusive native slot and hash through close.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_sync_clippings(
    path: Text,
    context: *mut c_void,
    transport: &Transport,
) -> bool {
    // SAFETY: path is borrowed from the current book until return.
    let Some(path) = (unsafe { path.bytes() }) else {
        return false;
    };
    if context.is_null() || !load(path) {
        return false;
    }
    // SAFETY: reader open constructed this exclusive slot and lends the hash until close.
    let ok = unsafe { client::sync(context, transport) };
    unload();
    ok
}
