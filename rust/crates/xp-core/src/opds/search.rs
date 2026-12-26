#![forbid(unsafe_code)]
//! OpenSearch descriptions and the SDK's subset of URI templates.
use super::{
    assign, contains,
    stream::{attr, local, Stream},
    Error, Vec, MAX_HREF,
};
use crate::xml::Kind;

#[derive(Default)]
pub struct Description {
    xml: Stream,
    template: Vec<u8>,
    atom: bool,
}
impl Description {
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.parse(bytes, false)
    }
    pub fn finish(&mut self) -> Result<(), Error> {
        self.parse(&[], true)
    }
    pub fn template(&self) -> &[u8] {
        &self.template
    }
    fn parse(&mut self, bytes: &[u8], last: bool) -> Result<(), Error> {
        self.xml.run(bytes, last, |e, name| {
            if e.kind != Kind::Start || local(name) != b"Url" || self.atom {
                return Ok(());
            }
            let Some(url) = attr(e, b"template", false) else {
                return Ok(());
            };
            if url.len() <= MAX_HREF && contains(url, b"{searchTerms}") {
                let atom = attr(e, b"type", false).is_some_and(|t| contains(t, b"atom+xml"));
                if self.template.is_empty() || atom {
                    assign(&mut self.template, url, MAX_HREF)?;
                    self.atom = atom;
                }
            }
            Ok(())
        })
    }
}

pub fn percent_encode(value: &[u8]) -> Result<Vec<u8>, Error> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::new();
    out.try_reserve_exact(value.len().checked_mul(3).ok_or(Error::Allocation)?)?;
    for &c in value {
        if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) {
            out.push(c);
        } else {
            out.extend_from_slice(&[b'%', HEX[(c >> 4) as usize], HEX[(c & 15) as usize]]);
        }
    }
    Ok(out)
}

fn query_var(mut var: &[u8]) -> Option<&[u8]> {
    if let Some(i) = var.iter().position(|&c| c == b':') {
        if !var.get(i + 1).is_some_and(u8::is_ascii_digit) {
            var = &var[i + 1..];
        }
    }
    while matches!(var.last(), Some(b'?' | b'*')) {
        var = &var[..var.len() - 1];
    }
    let name = var.split(|&c| c == b':').next()?;
    matches!(name, b"query" | b"searchTerms" | b"q").then_some(name)
}

/// Expand before resolving the URL. Resolution would escape the braces.
pub fn expand(mut template: &[u8], encoded_query: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut append = |bytes: &[u8]| -> Result<(), Error> {
        out.try_reserve(bytes.len())?;
        out.extend_from_slice(bytes);
        Ok(())
    };
    while let Some(i) = template.iter().position(|&c| c == b'{') {
        let rest = &template[i + 1..];
        let Some(end) = rest.iter().position(|&c| c == b'}') else {
            break;
        };
        append(&template[..i])?;
        template = &rest[end + 1..];
        let expr = &rest[..end];
        if let [sep @ (b'?' | b'&'), vars @ ..] = expr {
            if let Some(name) = vars.split(|&c| c == b',').find_map(query_var) {
                append(&[*sep])?;
                append(name)?;
                append(b"=")?;
                append(encoded_query)?;
            }
        } else if query_var(expr).is_some() {
            append(encoded_query)?;
        }
    }
    append(template)?;
    Ok(out)
}
