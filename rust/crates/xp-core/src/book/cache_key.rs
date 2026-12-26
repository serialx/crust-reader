#![forbid(unsafe_code)]
// Slash, format prefix and up to 20 decimal digits of the native path hash.
pub const MAX_LEN: usize = 26;

pub const IDENTIFIED_MAX: usize = MAX_LEN + 2 + 20 + 10;

pub fn key(hash: u64, xtc: bool, out: &mut [u8; MAX_LEN]) -> &[u8] {
    format_key(hash, xtc, None, out)
}

pub fn identified(hash: u64, identity: (u64, u32), out: &mut [u8; IDENTIFIED_MAX]) -> &[u8] {
    format_key(hash, false, Some(identity), out)
}

const ROOT: &[u8] = b"/.crosspoint";
pub const DIRECTORY_MAX: usize = ROOT.len() + IDENTIFIED_MAX;

/// A complete, NUL-terminated reflowable book directory. Format from the end
/// so the prefix and the key share a single buffer even for the longest name.
pub fn directory(
    hash: u64,
    identity: Option<(u64, u32)>,
    out: &mut [u8; DIRECTORY_MAX + 1],
) -> &[u8] {
    let len = format_key(hash, false, identity, &mut out[ROOT.len()..DIRECTORY_MAX]).len();
    let key = DIRECTORY_MAX - len;
    let start = key - ROOT.len();
    out[start..key].copy_from_slice(ROOT);
    out[DIRECTORY_MAX] = 0;
    &out[start..]
}

/// Select the identity folder, migrating a path-only cache only after
/// reading the source. Old sections contain absolute paths into that folder.
pub fn use_current<P: ?Sized, E>(
    current: &P,
    legacy: &P,
    identified: bool,
    exists: impl Fn(&P) -> bool,
    clear_sections: impl FnOnce(&P) -> Result<bool, E>,
    rename: impl FnOnce(&P, &P) -> bool,
) -> Result<bool, E> {
    if exists(current) || !exists(legacy) {
        return Ok(true);
    }
    Ok(identified && clear_sections(legacy)? && rename(legacy, current))
}

fn decimal(mut hash: u64, out: &mut [u8]) -> usize {
    let mut start = out.len();
    loop {
        start -= 1;
        out[start] = b'0' + (hash % 10) as u8;
        hash /= 10;
        if hash == 0 {
            break;
        }
    }
    start
}

fn format_key(hash: u64, xtc: bool, identity: Option<(u64, u32)>, out: &mut [u8]) -> &[u8] {
    let mut end = out.len();
    if let Some((size, time)) = identity {
        for n in [u64::from(time), size] {
            end = decimal(n, &mut out[..end]) - 1;
            out[end] = b'_';
        }
    }
    let start = decimal(hash, &mut out[..end]);
    let prefix: &[u8] = if xtc { b"/xtc_" } else { b"/epub_" };
    out[start - prefix.len()..start].copy_from_slice(prefix);
    &out[start - prefix.len()..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_folders() {
        let mut buf = [0; IDENTIFIED_MAX];
        assert_eq!(identified(42, (0, 0), &mut buf), b"/epub_42_0_0");
        assert_eq!(
            identified(u64::MAX, (u64::MAX, u32::MAX), &mut buf),
            b"/epub_18446744073709551615_18446744073709551615_4294967295"
        );
    }

    #[test]
    fn legacy_folders() {
        let mut buf = [0; MAX_LEN];
        assert_eq!(key(0, false, &mut buf), b"/epub_0");
        assert_eq!(
            key(u64::MAX, false, &mut buf),
            b"/epub_18446744073709551615"
        );
        assert_eq!(key(123, true, &mut buf), b"/xtc_123");
    }
}
