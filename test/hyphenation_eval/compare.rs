#![feature(optimize_attribute)]
#![forbid(unsafe_code)]
use std::io::{self, BufRead};
use xp_core::{text, utf8};

#[path = "../../rust/crates/xp-layout/src/hyphen/mod.rs"]
mod current;
#[path = "frozen/src/hyphen/mod.rs"]
mod old;

fn main() {
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    let mut count = [0; 11];
    let mut points = [0; 11];
    for line in io::stdin().lock().split(b'\n') {
        let line = line.unwrap();
        let (tag, word) = line.split_at(2);
        let id = old::language(tag);
        assert_eq!(current::language(tag), id);
        count[id as usize] += 1;
        for fallback in [false, true] {
            expected.clear();
            actual.clear();
            old::breaks(id, word, fallback, &mut |b| {
                expected.push((b.byte_offset, b.insert_hyphen))
            });
            current::breaks(id, word, fallback, &mut |b| {
                actual.push((b.byte_offset, b.insert_hyphen))
            });
            if expected != actual {
                eprintln!(
                    "break mismatch for {:?}, fallback {fallback}",
                    String::from_utf8_lossy(&line)
                );
                std::process::exit(1);
            }
            points[id as usize] += actual.len();
        }
    }
    for (i, n) in count.iter().enumerate() {
        assert!(*n > 0 && points[i] > 0);
        println!("{i}: {n} words, {} breaks", points[i]);
    }
}
