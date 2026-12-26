#![forbid(unsafe_code)]
use super::{extend, Error, Vec, LIMIT};

struct Cookie {
    domain: Vec<u8>,
    name: Vec<u8>,
    value: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Jar {
    cookies: Vec<Cookie>,
    bytes: usize,
}

fn space(c: &u8) -> bool {
    matches!(*c, b' ' | b'\t'..=b'\r')
}

fn domain(attrs: &[u8]) -> Option<&[u8]> {
    let pos = attrs
        .windows(7)
        .position(|s| s.eq_ignore_ascii_case(b"domain="))?;
    let mut s = attrs[pos + 7..].split(|&b| b == b';').next()?;
    while s.first().is_some_and(|c| space(c) || *c == b'.') {
        s = &s[1..];
    }
    while s.last().is_some_and(space) {
        s = &s[..s.len() - 1];
    }
    (!s.is_empty()).then_some(s)
}

impl Jar {
    pub(super) fn store(&mut self, host: &[u8], header: &[u8]) -> Result<(), Error> {
        let (pair, attrs) = header.split_at(
            header
                .iter()
                .position(|&b| b == b';')
                .unwrap_or(header.len()),
        );
        let Some(eq) = pair.iter().position(|&b| b == b'=') else {
            return Ok(());
        };
        let mut name = &pair[..eq];
        while name.first().is_some_and(space) {
            name = &name[1..];
        }
        if name.is_empty() {
            return Ok(());
        }
        let domain = domain(attrs).unwrap_or(host);
        let value = &pair[eq + 1..];
        let existing = self
            .cookies
            .iter_mut()
            .find(|c| c.domain == domain && c.name == name);
        let bytes = self.bytes + value.len() + domain.len() + name.len()
            - existing
                .as_ref()
                .map_or(0, |c| c.value.len() + c.domain.len() + c.name.len());
        if bytes > LIMIT {
            return Err(Error::Allocation);
        }
        self.bytes = bytes;
        let copy = |s: &[u8]| -> Result<Vec<u8>, Error> {
            let mut v = Vec::new();
            v.try_reserve_exact(s.len())?;
            v.extend_from_slice(s);
            Ok(v)
        };
        if let Some(c) = existing {
            c.value = copy(value)?;
        } else {
            self.cookies.try_reserve(1)?;
            self.cookies.push(Cookie {
                domain: copy(domain)?,
                name: copy(name)?,
                value: copy(value)?,
            });
        }
        Ok(())
    }

    pub(super) fn header(&self, host: &[u8]) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        for c in &self.cookies {
            if host
                .strip_suffix(c.domain.as_slice())
                .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(b"."))
            {
                if !out.is_empty() {
                    extend(&mut out, b"; ")?;
                }
                extend(&mut out, &c.name)?;
                extend(&mut out, b"=")?;
                extend(&mut out, &c.value)?;
            }
        }
        Ok(out)
    }
}
