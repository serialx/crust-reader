#![forbid(unsafe_code)]
extern crate std;

use super::*;
use std::{path::Path, process::Command};

// Frozen ab47132e7 read. The format and validation are shared intentionally.
fn reference(kind: Kind, input: &[u8], detail: &mut Diagnostic) -> Result<(Record, usize), Error> {
    let size = kind.size();
    if input.len() < size {
        return Err(Error::NeedInput(size));
    }
    let mut record = Record {
        kind: kind as u32,
        ..Record::default()
    };
    let mut pos = 0;
    for (&width, value) in kind.widths().iter().zip(&mut record.values) {
        let width = usize::from(width);
        let mut bytes = [0; 4];
        bytes[..width].copy_from_slice(&input[pos..pos + width]);
        *value = u32::from_le_bytes(bytes);
        pos += width;
    }
    validate(&record, detail)?;
    Ok((record, size))
}

fn compare(kind: Kind, input: &[u8]) -> Result<(Record, usize), Error> {
    let mut expected = Diagnostic {
        element: 42,
        ..Diagnostic::default()
    };
    let mut actual = expected;
    let old = reference(kind, input, &mut expected);
    let new = decode_detailed(kind, input, &mut actual);
    assert_eq!((new, actual), (old, expected), "{kind:?} {input:?}");
    new
}

#[test]
fn every_record_and_cut() {
    for raw in 0..=15 {
        let kind = Kind::from_raw(raw).unwrap();
        let mut record = Record {
            kind: raw,
            values: [1; FIELD_COUNT],
        };
        match kind {
            Kind::Header => record.values[0] = u32::from(VERSION),
            Kind::TextHeader => record.values[3] = 0xffff,
            Kind::BlockStyle => record.values[15] = 0x8123_45ef,
            Kind::Position => record.values[0] = 0xfe02,
            _ => {}
        }
        let mut bytes = [0xa5; HEADER_SIZE + 1];
        let size = encode(&record, &mut bytes).unwrap();
        for cut in 0..size {
            assert_eq!(compare(kind, &bytes[..cut]), Err(Error::NeedInput(size)));
        }
        assert_eq!(
            compare(kind, &bytes[..size]).unwrap(),
            compare(kind, &bytes).unwrap()
        );
    }
}

#[test]
fn invalid_fields_and_diagnostics() {
    use Kind::*;
    // Other fields start at one. A text header starts with a continuation.
    for (kind, index, value) in [
        (Header, 0, 0),
        (TextHeader, 1, 4),
        (TextHeader, 0, 10001),
        (TextHeader, 3, 1),
        (TextHeader, 0, 0),
        (TextHeader, 2, 0),
        (Rule, 2, 0),
        (Rule, 3, 0),
        (DropCap, 3, 0),
        (DropCap, 5, 0),
        (DropCap, 5, 13),
        (Border, 5, 5),
        (Border, 11, 255),
        (Border, 2, 0),
        (Border, 3, 0),
        (ElementTag, 0, 0),
        (ElementTag, 0, 6),
        (WordFontFlag, 0, 2),
        (FootnoteCount, 0, 17),
        (LinkCount, 0, 33),
        (LinkGeometry, 2, 0),
        (LinkGeometry, 3, 0x8000),
    ] {
        let mut record = Record {
            kind: kind as u32,
            values: [1; FIELD_COUNT],
        };
        if kind == TextHeader {
            record.values[3] = 0xffff;
        }
        record.values[index] = value;
        let mut bytes = [0; HEADER_SIZE];
        let size = encode(&record, &mut bytes).unwrap();
        assert_eq!(compare(kind, &bytes[..size]), Err(Error::Invalid));
    }
    // Display offsets cannot be present on an empty line.
    assert_eq!(
        compare(TextHeader, &[0, 0, 2, 0, 0, 255, 255]),
        Err(Error::Invalid)
    );
}

#[test]
fn section_archives() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/section_golden");
    let output = Command::new("python3")
        .current_dir(fixtures)
        .args([
            "-B",
            "-c",
            r#"
from pathlib import Path
from run import read_archive
import sys
for archive in sorted(Path("goldens").glob("sections*.tar.gz")):
    for data in read_archive(archive).values():
        sys.stdout.buffer.write(len(data).to_bytes(4, "little") + data)
"#,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}",
        std::string::String::from_utf8_lossy(&output.stderr)
    );
    let mut rest = output.stdout.as_slice();
    let mut count = 0;
    while !rest.is_empty() {
        let (length, bytes) = rest.split_at(4);
        let (section, next) =
            bytes.split_at(u32::from_le_bytes(length.try_into().unwrap()) as usize);
        rest = next;
        count += 1;
        // Historical sections use different record boundaries. Cover every
        // possible field start, including unaligned and overlapping reads.
        for kind in [Kind::U8, Kind::U16, Kind::U32] {
            for field in section.windows(kind.size()) {
                compare(kind, field).unwrap();
            }
        }
    }
    assert_eq!(count, 312 + 18 + 5);
}
