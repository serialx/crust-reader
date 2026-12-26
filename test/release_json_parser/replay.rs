//! Replay each independent C++ session, including resets and partial tokens.
#![forbid(unsafe_code)]
use std::{
    ffi::CStr,
    io::{self, Read},
};
use xp_core::ota::release::{Release, Scratch};

fn number(input: &mut &[u8]) -> usize {
    usize::from_ne_bytes(
        input
            .split_off(..size_of::<usize>())
            .unwrap()
            .try_into()
            .unwrap(),
    )
}
fn field<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let n = number(input);
    input.split_off(..n).unwrap()
}

fn main() {
    let mut data = Vec::new();
    io::stdin().read_to_end(&mut data).unwrap();
    let mut input = &data[..];
    let mut feeds = 0;
    while !input.is_empty() {
        assert_eq!(input.split_off_first(), Some(&1));
        let mut scratch = Scratch {
            tag: [0; 32],
            url: [0; 512],
            pending: [0; 512],
            token: [0; 2047],
        };
        let mut parser = Release::new(&mut scratch);
        loop {
            let target = field(&mut input);
            let name = &mut parser.fields.asset;
            name.fill(0);
            if target.len() < name.len() {
                name[..target.len()].copy_from_slice(target);
            }
            parser.feed(field(&mut input));
            let f = &parser.fields;
            feeds += 1;
            assert_eq!(input.split_off_first(), Some(&u8::from(f.has_tag)));
            assert_eq!(input.split_off_first(), Some(&u8::from(f.found)));
            assert_eq!(
                field(&mut input),
                CStr::from_bytes_until_nul(f.tag).unwrap().to_bytes()
            );
            assert_eq!(
                field(&mut input),
                CStr::from_bytes_until_nul(f.url).unwrap().to_bytes()
            );
            assert_eq!(number(&mut input), f.size);
            if input.first() != Some(&0) {
                break;
            }
            input = &input[1..];
        }
    }
    assert!(feeds > 10000);
    println!("{feeds} release prefixes matched");
}
