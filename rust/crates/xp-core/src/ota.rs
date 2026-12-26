#![forbid(unsafe_code)]
//! OTA policy without allocation or platform access.
pub mod release;

type Version = (i32, i32, i32, i32);

fn component(input: &mut &[u8]) -> Option<i32> {
    let mut value = 0i32;
    let start = input.len();
    while let Some(&byte) = input.first().filter(|b| b.is_ascii_digit()) {
        value = value.checked_mul(10)?.checked_add(i32::from(byte - b'0'))?;
        *input = &input[1..];
    }
    (input.len() != start).then_some(value)
}

fn version(mut input: &[u8], require_crust: bool) -> Option<(Version, &[u8])> {
    let major = component(&mut input)?;
    input = input.strip_prefix(b".")?;
    let minor = component(&mut input)?;
    input = input.strip_prefix(b".")?;
    let patch = component(&mut input)?;
    let revision = if let Some(mut rest) = input.strip_prefix(b"-crust.") {
        let n = component(&mut rest)?;
        input = rest;
        n
    } else if require_crust || input.starts_with(b"-crust") {
        return None;
    } else {
        0
    };
    Some(((major, minor, patch, revision), input))
}

pub fn release_version(tag: &[u8]) -> Option<Version> {
    // Reserve the longest board name and the terminating NUL on every board.
    if tag.len() > 48 - b"crust--metalio_eink4.bin".len() - 1 {
        return None;
    }
    let (base, suffix) = version(tag, true)?;
    suffix.is_empty().then_some(base)
}

pub fn newer(available: bool, current: &[u8], latest: &[u8]) -> bool {
    if !available || current == latest {
        return false;
    }
    let Some(latest) = release_version(latest) else {
        return false;
    };
    let Some((base, suffix)) = version(current, false) else {
        return false;
    };
    if !suffix.is_empty() && !suffix.starts_with(b"-") && !suffix.starts_with(b"+") {
        return false;
    }
    latest > base || (latest == base && suffix.starts_with(b"-rc"))
}

/// ESP ROM crc32_le(UINT32_MAX, little_endian_seq, 4).
pub fn seq_crc(seq: u32) -> u32 {
    let mut crc = 0u32;
    for byte in seq.to_le_bytes() {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crust_updates() {
        for (current, latest, expected) in [
            ("2.1.0-crust.1", "2.1.0-crust.1", false),
            ("2.1.0-crust.1", "2.1.0-crust.2", true),
            ("2.1.0-crust.2", "2.1.0-crust.1", false),
            ("2.1.0-crust.9", "2.1.0-crust.10", true),
            ("2.1.0-crust.99", "2.1.1-crust.1", true),
            ("2.1.0-crust.2-rc+abc", "2.1.0-crust.2", true),
            ("2.1.0-crust.2-rc+abc", "2.1.0-crust.1", false),
            ("2.1.0-crust.1-dev-main-abc", "2.1.0-crust.1", false),
            ("2.1.0-crust.1-dev-topic-rc-fix-abc", "2.1.0-crust.1", false),
            ("2.1.0-crust.1-dev-main-abc", "2.1.0-crust.2", true),
            ("2.1.0-crust.1-slim", "2.1.0-crust.1", false),
            ("2.1.0-crust.1-slim", "2.1.0-crust.2", true),
            ("2.1.0", "2.1.0-crust.1", true),
            ("2.1.0", "12345.6789.1234-crust.1", true),
        ] {
            assert_eq!(
                newer(true, current.as_bytes(), latest.as_bytes()),
                expected,
                "{current} -> {latest}"
            );
        }
        assert!(!newer(false, b"2.1.0", b"2.1.0-crust.1"));
    }

    #[test]
    fn invalid_versions() {
        for bad in [
            "2.1.1",
            "v2.1.1-crust.1",
            "2.1-crust.1",
            "2.1.0-crust.",
            "2.1.0-crust.1-rc.1",
            "2.1.0-crust.1x",
            "+2.1.0-crust.1",
            "2.-1.0-crust.1",
            "2.1.0-crust.+1",
            "2.1.0-crust.-1",
            " 2.1.0-crust.1",
            "2. 1.0-crust.1",
            "2.1.0-crust.1 ",
            "2147483648.0.0-crust.1",
            "2.1.0-crust.4294967296",
            "12345.6789.12345-crust.1",
        ] {
            assert!(!newer(true, b"1.0.0", bad.as_bytes()), "{bad}");
        }
        for bad in [
            "1",
            "1.2",
            "1.2.3-crust.",
            "1.2.3-crust.1x",
            "1.2.3-crust.4294967296",
        ] {
            assert!(!newer(true, bad.as_bytes(), b"2.1.0-crust.1"), "{bad}");
        }
    }
}
