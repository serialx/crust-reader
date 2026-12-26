#![forbid(unsafe_code)]
//! Hash the SFNT directory including its per-table checksums. Streamed fonts
//! need only their header and directory, never a scan of the full glyph file.
fn hash(initial: u32, bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(initial, |h, &b| (h ^ u32::from(b)).wrapping_mul(16777619))
}

pub fn font_id(name: &[u8], key: u32, points: u8, ui: bool) -> i32 {
    let salt = hash(2166136261, b"TTF-content-v1\0");
    let family = hash(hash(salt, name), &[0]);
    let id = hash(hash(family, &key.to_be_bytes()), &[points, u8::from(ui)]) as i32;
    if id == 0 {
        1
    } else {
        id
    }
}

pub fn content_key(sizes: [u32; 4], mut read: impl FnMut(usize, u32, &mut [u8]) -> bool) -> u32 {
    let mut key = 2166136261;
    for (index, size) in sizes.into_iter().enumerate() {
        key = hash(key, &size.to_le_bytes());
        let mut header = [0; 12];
        if size < 12 || !read(index, 0, &mut header) {
            continue;
        }
        let mut base = 0;
        if &header[..4] == b"ttcf" {
            let mut offset = [0; 4];
            if !read(index, 12, &mut offset) {
                continue;
            }
            base = u32::from_be_bytes(offset);
            if base > size - 12 || !read(index, base, &mut header) {
                continue;
            }
        }
        key = hash(key, &header);
        let count = u16::from_be_bytes([header[4], header[5]]).min(256);
        let mut records = [0; 256];
        for done in (0..count).step_by(16) {
            let part = &mut records[..usize::from((count - done).min(16)) * 16];
            let Some(offset) = (base + 12).checked_add(16 * u32::from(done)) else {
                break;
            };
            if !read(index, offset, part) {
                break;
            }
            key = hash(key, part);
        }
    }
    key | 1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksums_and_role_distinguish_equal_length_fonts() {
        let mut data = [0; 30];
        data[5] = 1;
        let key = |src: &[u8]| {
            content_key([30, 0, 0, 0], |i, offset, dest| {
                assert_eq!(i, 0);
                let start = offset as usize;
                dest.copy_from_slice(&src[start..start + dest.len()]);
                true
            })
        };
        let first = key(&data);
        data[29] = 1;
        assert_eq!(first, key(&data));
        data[16] = 1;
        assert_ne!(first, key(&data));
        assert_ne!(
            font_id(b"Test", first, 12, false),
            font_id(b"Test", first, 12, true)
        );
    }
}

/// Read only enough of a streamed font to cover lookup and metric tables.
/// TTC and malformed directories keep the conservative one MiB ceiling.
pub fn prefix_bytes(size: usize, mut read: impl FnMut(&mut [u8]) -> bool) -> usize {
    const LIMIT: usize = 1024 * 1024;
    let fallback = size.min(LIMIT);
    let mut header = [0; 12];
    if size < 12
        || !read(&mut header)
        || !matches!(&header[..4], b"\0\x01\0\0" | b"OTTO" | b"true" | b"typ1")
    {
        return fallback;
    }
    let count = usize::from(u16::from_be_bytes([header[4], header[5]]));
    let mut needed = 12 + count * 16;
    if count == 0 || count > 128 || needed > size {
        return fallback;
    }
    let mut found = false;
    let mut records = [0; 256];
    for done in (0..count).step_by(16) {
        let part = &mut records[..(count - done).min(16) * 16];
        if !read(part) {
            return fallback;
        }
        for record in part.chunks_exact(16) {
            if !matches!(
                &record[..4],
                b"head"
                    | b"hhea"
                    | b"maxp"
                    | b"OS/2"
                    | b"cmap"
                    | b"loca"
                    | b"hmtx"
                    | b"kern"
                    | b"fvar"
                    | b"avar"
                    | b"cvt "
                    | b"fpgm"
                    | b"prep"
            ) {
                continue;
            }
            let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
            let length = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
            if offset > size || length > size - offset || offset >= LIMIT {
                continue;
            }
            if offset + length > LIMIT {
                return fallback;
            }
            needed = needed.max(offset + length);
            found = true;
        }
    }
    if found {
        needed
    } else {
        fallback
    }
}

#[test]
fn streamed_prefix_skips_glyph_data_and_rejects_partial_tables() {
    let mut data = [0; 44];
    data[..6].copy_from_slice(b"OTTO\0\x02");
    data[12..16].copy_from_slice(b"cmap");
    data[20..24].copy_from_slice(&44u32.to_be_bytes());
    data[24..28].copy_from_slice(&256u32.to_be_bytes());
    data[28..32].copy_from_slice(b"glyf");
    data[36..40].copy_from_slice(&300u32.to_be_bytes());
    data[40..44].copy_from_slice(&1000000u32.to_be_bytes());
    let prefix = |src: &[u8]| {
        let mut pos = 0;
        prefix_bytes(2000000, |dst| {
            let Some(slice) = src.get(pos..pos + dst.len()) else {
                return false;
            };
            dst.copy_from_slice(slice);
            pos += dst.len();
            true
        })
    };
    assert_eq!(prefix(&data), 300);
    assert_eq!(prefix(&data[..43]), 1048576);
    data[20..24].copy_from_slice(&1048500u32.to_be_bytes());
    assert_eq!(prefix(&data), 1048576);
}
