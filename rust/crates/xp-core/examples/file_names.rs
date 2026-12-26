#![forbid(unsafe_code)]
//! Compare native card names with the Rust book helpers and the candidate numeric ordering.
#![forbid(unsafe_code)]

use std::{cmp::Ordering, process::Command};
use xp_core::{
    book::residual::{extension, txt_kind, txt_title},
    epub::{decode_href, normalize_href},
    utf8::safe_truncate,
};

fn digits(mut bytes: &[u8]) -> (&[u8], &[u8]) {
    while let [b'0', rest @ ..] = bytes {
        bytes = rest;
    }
    let n = bytes
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(bytes.len());
    bytes.split_at(n)
}

fn less(mut left: &[u8], mut right: &[u8], directories: bool) -> bool {
    if directories {
        let dir = left.last() == Some(&b'/');
        if dir != (right.last() == Some(&b'/')) {
            return dir;
        }
    }
    loop {
        let ([a, rest_a @ ..], [b, rest_b @ ..]) = (left, right) else {
            return left.len() < right.len();
        };
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let (a, x) = digits(left);
            let (b, y) = digits(right);
            if a.len() != b.len() {
                return a.len() < b.len();
            }
            match a.cmp(b) {
                Ordering::Equal => (left, right) = (x, y),
                order => return order.is_lt(),
            }
        } else {
            let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
            if a != b {
                return a < b;
            }
            (left, right) = (rest_a, rest_b);
        }
    }
}

fn take<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let (field, rest) = input[1..].split_at(input[0] as usize);
    *input = rest;
    field
}

fn main() {
    let output = Command::new(std::env::args_os().nth(1).expect("native probe"))
        .output()
        .expect("run native probe");
    assert!(output.status.success());
    let (&count, mut input) = output.stdout.split_first().unwrap();
    let count = usize::from(count);
    let mut names = Vec::new();
    let mut orders = Vec::new();
    let mut scratch = Vec::new();
    while !input.is_empty() {
        let name = take(&mut input);
        let visible = name.split(|&b| b == 0).next().unwrap();
        names.push(visible);
        decode_href(&mut scratch, name).unwrap();
        assert_eq!(take(&mut input), scratch);
        normalize_href(&mut scratch, name).unwrap();
        assert_eq!(take(&mut input), scratch);
        let parent = name.iter().rposition(|&b| b == b'/').unwrap_or(0);
        assert_eq!(
            take(&mut input),
            if parent == 0 { b"/" } else { &name[..parent] }
        );
        assert_eq!(take(&mut input), txt_title(name));
        for flag in [
            !matches!(name, b"" | b"." | b"..") && !name.iter().any(|b| matches!(b, b'/' | b'\\')),
            txt_kind(name) != 0,
            extension(name, b".xtc") || extension(name, b".xtch"),
            extension(name, b".epub") || extension(name, b".txt") || extension(name, b".md"),
            extension(name, b""),
            extension(name, b"TxT"),
        ] {
            assert_eq!(input[0], u8::from(flag));
            input = &input[1..];
        }
        for n in 0..=name.len() + 2 {
            scratch.clear();
            scratch.extend(visible.iter().take(n.saturating_sub(1)).map(|&b| match b {
                1..=32 | b'\\' | b'/' | b':' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|' => b'-',
                other => other,
            }));
            assert_eq!(take(&mut input), &scratch[..safe_truncate(&scratch)]);
        }
        let (row, rest) = input.split_at(if name.is_empty() { count } else { 2 * count });
        orders.push(row);
        input = rest;
    }
    assert!(names.len() >= 768);
    let mut faults = 0;
    for (&name, row) in names.iter().zip(orders) {
        let mut expected = row.iter();
        for &other in &names[1..=count] {
            for dirs in [false, true] {
                if dirs && name.is_empty() {
                    continue;
                }
                let native = *expected.next().unwrap() != 0;
                assert_eq!(native, less(name, other, dirs));
                faults += usize::from(native != (name < other));
            }
        }
    }
    assert!(faults > 0, "lexical sort mutation escaped");
    println!("{} names, {faults} lexical sort differences", names.len());
}
