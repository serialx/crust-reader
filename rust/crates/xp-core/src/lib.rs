#![deny(unsafe_code)]
#![feature(optimize_attribute)]
#![no_std]

pub mod bidi;
pub mod book;
pub mod book_io;
pub mod css;
pub mod epub;
pub mod font;
pub mod gif;
pub mod glyph;
pub mod i18n;
pub mod image;
pub mod inflate;
pub mod json;
pub mod library;
pub mod page;
pub mod png;
pub mod sdfont;
pub mod section;
pub mod text;
pub mod textm;
pub mod utf8;
#[cfg(feature = "web-wire")]
pub mod web_wire;
pub mod xml;
pub mod xtc;
pub mod zip;

/// FNV-1a 64, matching ZipFile::fnvHash64 over raw bytes.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    hash
}

/// CRC-32/ISO-HDLC (IEEE), matching miniz mz_crc32(0, bytes, len).
#[optimize(speed)]
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32_extend(0, bytes)
}

/// Continue the CRC of an earlier byte range.
#[optimize(speed)]
pub fn crc32_extend(previous: u32, bytes: &[u8]) -> u32 {
    // Four bits per lookup keeps the read-only table at 64 bytes.
    const NIBBLES: [u32; 16] = {
        let mut table = [0; 16];
        let mut i = 0;
        while i < table.len() {
            let mut bits = i as u32;
            let mut n = 0;
            while n < 4 {
                bits = (bits >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(bits & 1));
                n += 1;
            }
            table[i] = bits;
            i += 1;
        }
        table
    };
    let mut crc = !previous;
    for &byte in bytes {
        crc ^= u32::from(byte);
        crc = (crc >> 4) ^ NIBBLES[(crc & 15) as usize];
        crc = (crc >> 4) ^ NIBBLES[(crc & 15) as usize];
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_known_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a64(&[0]), 0xaf63_bd4c_8601_b7df);
        assert_eq!(fnv1a64(&[0, 0x7f, 0x80, 0xff, 0, 1]), 0x31f7_d55d_e14a_fa42);
        assert_eq!(fnv1a64(&[0xff, 0x80, 0, 0x7f]), 0xbe1e_db67_05cc_2dd3);
    }

    #[test]
    fn crc_known_vectors() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(
            crc32(b"The quick brown fox jumps over the lazy dog"),
            0x414f_a339
        );
        assert_eq!(crc32(&[0]), 0xd202_ef8d);
        assert_eq!(crc32(&[0xff]), 0xff00_0000);
        assert_eq!(crc32(&[0, 0x7f, 0x80, 0xff, 0, 1]), 0xee86_64fd);
        assert_eq!(crc32(&[0xff, 0x80, 0, 0x7f]), 0xdece_aec0);
    }
}

pub mod strip;

pub mod sync;

pub mod ota;

pub mod assets;

pub mod opds;

pub mod catalog_list;
