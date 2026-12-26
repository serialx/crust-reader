#![deny(unsafe_code)]
use super::{app_abi, log, Text, XpEpubLeaves};
mod device;

// Plugin event variables are C strings even though the wire view has length 32.
pub(in crate::app::epub) struct DocumentId([u8; 33]);
impl AsRef<[u8]> for DocumentId {
    fn as_ref(&self) -> &[u8] {
        &self.0[..32]
    }
}
impl DocumentId {
    pub(in crate::app::epub) fn wire(&self) -> app_abi::Text {
        app_abi::Text::from_bytes(self.as_ref())
    }
}

pub(in crate::app::epub) fn calculate(leaves: &XpEpubLeaves, path: &Text) -> Option<DocumentId> {
    hash(leaves, path, false, false)
}

// Manual sync skips failed seeks, hashes short reads and rejects a negative read.
// The event writer instead requires every sample to be complete.
#[inline(never)]
pub(in crate::app::epub) fn hash(
    leaves: &XpEpubLeaves,
    path: &Text,
    manual: bool,
    filename: bool,
) -> Option<DocumentId> {
    compute(leaves, path, manual, filename, false)
}

pub(in crate::app::epub) fn history(leaves: &XpEpubLeaves, path: &Text) -> Option<DocumentId> {
    compute(
        leaves,
        path,
        true,
        crate::app::exchange::history_filename(),
        true,
    )
}

#[inline(never)]
fn compute(
    leaves: &XpEpubLeaves,
    path: &Text,
    manual: bool,
    filename: bool,
    history: bool,
) -> Option<DocumentId> {
    let storage = core::pin::pin!(device::Storage::default());
    let mut io = device::Document::new(storage);
    let bytes = path.bytes();
    let logged_path = &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())];
    let total;
    if filename {
        total = logged_path.len();
        let name = xp_core::sync::document::filename(logged_path);
        if name.is_empty() {
            return None;
        }
        io.begin();
        io.add(name);
    } else {
        if !io.open(path) {
            log::with_bytes(
                leaves,
                0,
                b"KODoc",
                &[b"Failed to open file: ", logged_path],
                format_args!(""),
            );
            return None;
        }
        let size = io.size() as usize;
        log::with_bytes(
            leaves,
            0,
            b"KODoc",
            &[b"Calculating hash for file: ", logged_path],
            format_args!(" (size: {size})"),
        );
        io.begin();
        let mut bytes = [0; 1024];
        let mut failed = false;
        total = xp_core::sync::document::for_each_sample(size, |offset, count| {
            if failed && !manual {
                return 0;
            }
            if !io.seek(offset as u32) {
                failed |= !manual;
                log::message(
                    leaves,
                    0,
                    b"KODoc",
                    format_args!("Failed to seek to offset {offset}"),
                );
                return 0;
            }
            // The plan never requests more than one 1024-byte sample.
            let Some(sample) = bytes.get_mut(..count).and_then(|buf| io.read(buf)) else {
                failed = true;
                return 0;
            };
            if !manual && sample.len() != count {
                failed = true;
                return 0;
            }
            if !sample.is_empty() {
                io.add(sample);
            }
            sample.len()
        });
        if failed {
            if manual {
                log::message(
                    leaves,
                    1,
                    b"KODoc",
                    format_args!("Incomplete document sample"),
                );
            }
            return None;
        }
    }
    let mut digest = [0; 16];
    io.finish(&mut digest);
    let mut text = [0; 33];
    for (byte, chars) in digest.iter().zip(text.as_chunks_mut::<2>().0.iter_mut()) {
        chars[0] = b"0123456789abcdef"[(byte >> 4) as usize];
        chars[1] = b"0123456789abcdef"[(byte & 15) as usize];
    }
    if filename && history {
        log::with_bytes(
            leaves,
            0,
            b"KODoc",
            &[
                b"Filename hash: ",
                &text[..32],
                b" (from '",
                xp_core::sync::document::filename(logged_path),
                b"')",
            ],
            format_args!(""),
        );
    } else {
        log::with_bytes(
            leaves,
            0,
            b"KODoc",
            &[b"Hash calculated: ", &text[..32]],
            format_args!(" (from {total} bytes)"),
        );
    }
    Some(DocumentId(text))
}

#[cfg(feature = "chapter-test")]
#[path = "../test_support/document.rs"]
mod tests;
