//! Match the ContentProtection RPC's permissive base64 reader, including
//! skipped padding and whitespace. Output encoding uses standard base64.
use aes_gcm::aes::Aes128;
use cbc::cipher::{BlockEncryptMut, KeyIvInit};

pub fn decode(text: &[u8], out: &mut [u8]) -> Option<usize> {
    let (mut word, mut bits, mut len) = (0u32, 0, 0);
    for &c in text {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        word = (word << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            *out.get_mut(len)? = (word >> bits) as u8;
            len += 1;
        }
    }
    Some(len)
}

pub fn encrypt(key: &[u8], iv: &[u8], bytes: &mut [u8]) -> bool {
    let Ok(mut cipher) = cbc::Encryptor::<Aes128>::new_from_slices(key, iv) else {
        return false;
    };
    let (blocks, tail) = bytes.as_chunks_mut::<16>();
    if !tail.is_empty() {
        return false;
    }
    for block in blocks {
        cipher.encrypt_block_mut(block.into())
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairing_fields_and_capacity() {
        let mut data = [0; 4];
        assert_eq!(decode(b"Y m9v\r\naw=\t=", &mut data), Some(4));
        assert_eq!(&data, b"book");
        assert_eq!(decode(b"Ym9vaw==", &mut data[..3]), None);
        assert_eq!(decode(b"*&", &mut data), None);
    }
    #[test]
    fn rpc_pads_before_the_cipher() {
        let mut data = [16; 32];
        assert!(encrypt(&[0; 16], &[0; 16], &mut data));
        assert_ne!(data, [16; 32]);
        assert!(crate::content::blocks(&[0; 16], &[0; 16], &mut data));
        assert_eq!(data, [16; 32]);
        assert!(!encrypt(&[0; 16], &[0; 16], &mut data[..19]));
        assert!(!encrypt(&[0; 15], &[0; 16], &mut data));
    }
}
