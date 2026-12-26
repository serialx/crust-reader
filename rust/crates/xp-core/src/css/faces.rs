#![forbid(unsafe_code)]
use super::{
    selector::hash,
    style::{trim, unquote},
    Error, Style, Vec,
};

/// Keep the bounded sidecar records packed, without a separate allocation per href.
#[derive(Default)]
pub struct Faces {
    pub count: u8,
    data: Vec<u8>,
}
impl Faces {
    pub fn records(&self) -> &[u8] {
        &self.data
    }
    pub fn append(
        &mut self,
        family: u32,
        flags: u8,
        base: &[u8],
        href: &[u8],
    ) -> Result<(), Error> {
        let len = base.len() + href.len();
        if self.count >= 32 || len > 255 || href.is_empty() || family == 0 || flags > 3 {
            return Err(Error::Invalid);
        }
        self.data
            .try_reserve_exact(len + 6)
            .map_err(|_| Error::OutOfMemory)?;
        self.data.extend_from_slice(&family.to_le_bytes());
        self.data.extend_from_slice(&[flags, len as u8]);
        self.data.extend_from_slice(base);
        self.data.extend_from_slice(href);
        self.count += 1;
        Ok(())
    }

    pub(super) fn parse(&mut self, body: &[u8], path: &[u8]) -> Result<(), Error> {
        let mut family = 0;
        let mut src = &b""[..];
        let mut weight = Style::default();
        let mut italic = false;
        for decl in body.split(|&c| c == b';') {
            let Some(i) = decl.iter().position(|&c| c == b':') else {
                continue;
            };
            let name = trim(&decl[..i]);
            let value = trim(&decl[i + 1..]);
            if name.eq_ignore_ascii_case(b"font-family") {
                let family_name = unquote(value);
                if !family_name.is_empty() {
                    family = hash(family_name);
                }
            } else if name.eq_ignore_ascii_case(b"src") {
                src = value;
            } else if name.eq_ignore_ascii_case(b"font-weight") {
                weight.declaration(decl);
            } else if name.eq_ignore_ascii_case(b"font-style") {
                italic = !value.eq_ignore_ascii_case(b"normal");
            }
        }
        if family == 0 || self.count >= 32 {
            return Ok(());
        }
        let base = &path[..path.iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1)];
        while let Some(start) = src.windows(4).position(|w| w == b"url(") {
            src = &src[start + 4..];
            let Some(end) = src.iter().position(|&c| c == b')') else {
                break;
            };
            let href = unquote(&src[..end]);
            src = &src[end + 1..];
            if href.is_empty()
                || href.starts_with(b"data:")
                || href.iter().rposition(|&c| c == b'.').is_some_and(|i| {
                    [b"woff".as_slice(), b"woff2", b"svg"]
                        .iter()
                        .any(|ext| href[i + 1..].eq_ignore_ascii_case(ext))
                })
            {
                continue;
            }
            if base.len() + href.len() <= 255 {
                return self.append(
                    family,
                    u8::from(weight.0[2] == 1) | (u8::from(italic) << 1),
                    base,
                    href,
                );
            }
            break;
        }
        Ok(())
    }
}
