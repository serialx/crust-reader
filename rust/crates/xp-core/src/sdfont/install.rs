#![forbid(unsafe_code)]
//! Names accepted for font installation, narrower than names found during discovery.
#![forbid(unsafe_code)]

fn valid_stem(name: &[u8]) -> bool {
    !name.is_empty()
        && name
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn filename(name: &[u8], suffix: &[u8]) -> bool {
    let (stem, extension) = name.split_at(name.len().saturating_sub(suffix.len()));
    extension.eq_ignore_ascii_case(suffix) && valid_stem(stem)
}

pub fn bitmap(name: &[u8]) -> bool {
    filename(name, b".cpfont")
}

pub fn vector(name: &[u8]) -> bool {
    filename(name, b".ttf") || filename(name, b".otf")
}
