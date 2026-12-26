#![forbid(unsafe_code)]
#[path = "../../rust/crates/xp-ffi/src/app/epub/book_owner/protection/name.rs"]
mod name;

use std::io::{self, Read};

fn main() {
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input).unwrap();
    let mut records = input.as_slice();
    while !records.is_empty() {
        let (length, rest) = records.split_at(4);
        let n = u32::from_le_bytes(length.try_into().unwrap()) as usize;
        let (bytes, tail) = rest.split_at(n);
        println!("{}", name::hash(bytes));
        records = tail;
    }
}
