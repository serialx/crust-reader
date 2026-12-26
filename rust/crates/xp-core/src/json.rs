#![forbid(unsafe_code)]
//! Byte-preserving JSON string output for streaming and bounded destinations.

/// Write quotes and escapes, lending ordinary input spans directly to the sink.
pub fn write_string<E>(
    bytes: &[u8],
    mut emit: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    emit(b"\"")?;
    write_content(bytes, &mut emit)?;
    emit(b"\"")
}

/// Quote display text while replacing each malformed UTF-8 sequence.
pub fn write_display<E>(
    bytes: &[u8],
    mut emit: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    emit(b"\"")?;
    for chunk in bytes.utf8_chunks() {
        write_content(chunk.valid().as_bytes(), &mut emit)?;
        if !chunk.invalid().is_empty() {
            emit("�".as_bytes())?;
        }
    }
    emit(b"\"")
}

pub fn write_content<E>(
    bytes: &[u8],
    emit: &mut (impl FnMut(&[u8]) -> Result<(), E> + ?Sized),
) -> Result<(), E> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        let unicode;
        let escape: &[u8] = match byte {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            b'\n' => b"\\n",
            b'\r' => b"\\r",
            b'\t' => b"\\t",
            8 => b"\\b",
            12 => b"\\f",
            0..=31 => {
                unicode = [
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    HEX[(byte >> 4) as usize],
                    HEX[(byte & 15) as usize],
                ];
                &unicode
            }
            _ => continue,
        };
        if start < index {
            emit(&bytes[start..index])?;
        }
        emit(escape)?;
        start = index + 1;
    }
    if start < bytes.len() {
        emit(&bytes[start..])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_escapes_and_raw_path_bytes() {
        let mut wire = [0; 40];
        let mut used = 0;
        write_string(b"a\x01\x1f/\xff\0\nz", |part| {
            wire[used..used + part.len()].copy_from_slice(part);
            used += part.len();
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(&wire[..used], b"\"a\\u0001\\u001f/\xff\\u0000\\nz\"");
    }
}

pub mod number;
pub mod parse_number;
pub mod reader;
