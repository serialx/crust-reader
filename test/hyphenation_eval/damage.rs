#![forbid(unsafe_code)]
use super::*;

// Exercise the production trie module from the temporary host build. Probe
// checked reads independently as well, even though embedding rejects damage.
pub fn probe(bytes: &[u8]) {
    let mut output = [0; MAX_CHARS];
    if let Some(dict) = Trie::open(bytes) {
        for word in [
            b".internationalization.".as_slice(),
            ".ответственность.".as_bytes(),
        ] {
            let offsets: Vec<_> = (0..word.len() as u8).collect();
            let _ = dict.apply(&mut word.to_vec(), &offsets, &mut output);
        }
    }
}
