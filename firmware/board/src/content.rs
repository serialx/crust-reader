//! Standard cipher operations used by the application's existing wrapped
//! book key and block formats. The board owns no persistent copy of a key.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce, Tag,
    aead::AeadInPlace,
    aes::{Aes128, Aes256},
};
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use sha2::{Digest, Sha256};

pub fn hash(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}

pub fn wrap(
    key: &[u8; 32],
    iv: &[u8; 12],
    aad: &[u8],
    data: &mut [u8],
    tag: &mut [u8; 16],
    seal: bool,
) -> bool {
    let cipher = Aes256Gcm::new(key.into());
    let nonce = Nonce::from_slice(iv);
    if seal {
        match cipher.encrypt_in_place_detached(nonce, aad, data) {
            Ok(value) => {
                tag.copy_from_slice(&value);
                true
            }
            Err(_) => false,
        }
    } else {
        cipher
            .decrypt_in_place_detached(nonce, aad, data, Tag::from_slice(tag))
            .is_ok()
    }
}

pub fn blocks(key: &[u8], iv: &[u8; 16], buf: &mut [u8]) -> bool {
    let (blocks, tail) = buf.as_chunks_mut::<16>();
    if !tail.is_empty() {
        return false;
    }
    match key.len() {
        16 => {
            let Ok(mut c) = cbc::Decryptor::<Aes128>::new_from_slices(key, iv) else {
                return false;
            };
            for block in blocks {
                c.decrypt_block_mut(block.into());
            }
        }
        32 => {
            let Ok(mut c) = cbc::Decryptor::<Aes256>::new_from_slices(key, iv) else {
                return false;
            };
            for block in blocks {
                c.decrypt_block_mut(block.into());
            }
        }
        _ => return false,
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapped_key_authenticates_header() {
        let mut key = [5; 32];
        let mut tag = [0; 16];
        assert!(wrap(
            &[3; 32], &[9; 12], b"reader", &mut key, &mut tag, true
        ));
        assert!(!wrap(
            &[3; 32], &[9; 12], b"changed", &mut key, &mut tag, false
        ));
        assert!(wrap(
            &[3; 32], &[9; 12], b"reader", &mut key, &mut tag, false
        ));
        assert_eq!(key, [5; 32]);
    }
    #[test]
    fn block_known_answer_and_rejected_lengths() {
        let mut data = [
            0x66, 0xe9, 0x4b, 0xd4, 0xef, 0x8a, 0x2c, 0x3b, 0x88, 0x4c, 0xfa, 0x59, 0xca, 0x34,
            0x2b, 0x2e,
        ];
        assert!(!blocks(&[0; 12], &[0; 16], &mut data));
        assert!(!blocks(&[0; 16], &[0; 16], &mut data[..15]));
        assert!(blocks(&[0; 16], &[0; 16], &mut data));
        assert_eq!(data, [0; 16]);
    }
}
