//! Compare old and shipping fast tables on every refill, including rejected streams.
use std::io::{self, Read};

fn main() {
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input).unwrap();
    let mut remaining = &input[..];
    let mut checked = 0;
    let mut output = 0;
    while !remaining.is_empty() {
        let mut field = || {
            let (bytes, rest) = remaining.split_at(4);
            remaining = rest;
            u32::from_le_bytes(bytes.try_into().unwrap()) as usize
        };
        let (wrapper, refill, limit, size) = (field(), field(), field(), field());
        let (src, rest) = remaining.split_at(size);
        remaining = rest;
        let mut a = old::inflate::core::DecompressorOxide::default();
        let mut b = new::inflate::core::DecompressorOxide::default();
        let (mut left, mut right) = ([0u8; 32768], [0u8; 32768]);
        let (mut consumed, mut written) = (0, 0);
        loop {
            let end = (consumed + refill).min(size);
            let bytes = &src[consumed..end];
            let at = written % left.len();
            let flags = wrapper as u32 | if end < size { 2 } else { 0 };
            let (s, used, n) = old::inflate::core::decompress_with_limit::<
                old::inflate::core::FastTables,
            >(&mut a, bytes, &mut left, at, limit, flags);
            let (t, got, m) = new::inflate::core::decompress_with_limit::<
                new::inflate::core::FastTables,
            >(&mut b, bytes, &mut right, at, limit, flags);
            assert_eq!(
                (s as i8, used, n),
                (t as i8, got, m),
                "case {checked}, offset {consumed}"
            );
            assert!(
                left[at..at + n] == right[at..at + n],
                "case {checked}, output {written}"
            );
            consumed += used;
            written += n;
            if s as i8 <= 0 || used + n == 0 {
                break;
            }
            assert!(written < 64 << 20);
        }
        output += written;
        checked += 1;
    }
    println!("{checked} identical schedules, {output} identical output bytes");
}
