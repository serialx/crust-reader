// SAFETY(unsafe_code): The C++ fixture owns the source file until the test process exits.
#![allow(dead_code)]
#[path = "../../rust/crates/xp-ffi/src/json.rs"]
mod json;
#[path = "../../rust/crates/xp-ffi/src/json_value.rs"]
mod json_value;

use json::{Source, Span};
use std::ffi::CStr;

unsafe extern "C" {
    safe fn manifest_fixture(truncated: bool) -> Source;
}

fn main() {
    let truncated = match std::env::args().nth(1).as_deref() {
        Some("RejectsTruncatedArrayAfterValidFamily") => true,
        Some("RevisitsOnlyRootFamiliesAcrossBufferBoundaries") => false,
        _ => panic!("unknown manifest case"),
    };
    let source = manifest_fixture(truncated);
    let input = source.reader();
    let mut root = Span::default();
    assert_eq!(json::document(&input, 10, &mut root), !truncated);
    if truncated {
        return;
    }
    let mut families = Span::default();
    assert!(json::member(&input, root, b"families", &mut families));
    for _ in 0..2 {
        let mut cursor = 0;
        let mut family = Span::default();
        for expected in [c"A,]", c"B"] {
            assert!(json::element(&input, families, &mut cursor, &mut family));
            let mut field = Span::default();
            assert!(json::member(&input, family, b"name", &mut field));
            let mut bytes = [0; 8];
            let mut len = 0;
            assert!(json::cstring(&input, field, Some(&mut bytes), &mut len));
            assert_eq!(len, expected.to_bytes().len());
            assert_eq!(CStr::from_bytes_until_nul(&bytes).unwrap(), expected);
        }
        assert!(json::element(&input, families, &mut cursor, &mut family));
        assert_eq!(family.kind, 0);
    }
}
