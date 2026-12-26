#![forbid(unsafe_code)]
use super::{alloc::vec::Vec, Error};

pub const DIRECTORY: &[u8] = b"/.crosspoint/bookmarks/";

pub fn path(book: &[u8]) -> Result<Vec<u8>, Error> {
    let name = book.get(1..).unwrap_or_default();
    let end = name
        .iter()
        .rposition(|byte| *byte == b'.')
        .unwrap_or(name.len());
    let length = DIRECTORY
        .len()
        .checked_add(end)
        .and_then(|n| n.checked_add(5))
        .ok_or(Error::Size)?;
    let mut path = Vec::new();
    path.try_reserve_exact(length)
        .map_err(|_| Error::Allocation)?;
    path.extend_from_slice(DIRECTORY);
    for byte in &name[..end] {
        path.push(if matches!(byte, b'/' | b'\\') {
            b'_'
        } else {
            *byte
        });
    }
    path.extend_from_slice(b".json");
    Ok(path)
}
