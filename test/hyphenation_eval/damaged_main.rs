#![forbid(unsafe_code)]
#![feature(optimize_attribute)]
use xp_core::{text, utf8};

#[path = "layout/src/hyphen/mod.rs"]
mod candidate;

fn main() {
    let mut total = 0;
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).unwrap();
        let tag = std::path::Path::new(&path)
            .file_stem()
            .unwrap()
            .as_encoded_bytes();
        let id = candidate::language(tag);
        assert!(candidate::data::valid(&data));
        // The compiled table has a damaged body or is truncated. No fallback
        // or explicit break should escape while the language is disabled.
        for fallback in [false, true] {
            candidate::breaks(
                id,
                "extraordinary-responsibility".as_bytes(),
                fallback,
                &mut |_| {
                    panic!("damaged table emitted a break");
                },
            );
        }
        let mut bad = data.clone();
        for pos in (0..160)
            .chain((160..data.len()).step_by((data.len() / 64).max(1)))
            .chain(data.len() - 8..data.len())
        {
            assert!(!candidate::data::valid(&data[..pos]));
            candidate::trie::probe(&data[..pos]);
            for bit in 0..8 {
                bad[pos] ^= 1 << bit;
                assert!(!candidate::data::valid(&bad));
                candidate::trie::probe(&bad);
                bad[pos] ^= 1 << bit;
            }
            total += 9;
        }
    }
    println!("{total} invalid tables rejected and probed");
    assert!(total > 20000);
}
