#![forbid(unsafe_code)]
//! The SDK scans tag-sized byte windows. It does not parse a DOM, reject
//! incomplete documents, or interpret arbitrary HTML entities.
use super::{extend, Error, Vec};

#[derive(Default)]
pub struct Form {
    pub found: bool,
    pub has_password: bool,
    pub action: Vec<u8>,
    pub body: Vec<u8>,
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t'..=b'\r')
}

fn find(html: &[u8], tag: &[u8]) -> Option<usize> {
    html.windows(tag.len()).enumerate().find_map(|(i, w)| {
        let next = html.get(i + tag.len()).copied().unwrap_or(b'>');
        (w.eq_ignore_ascii_case(tag) && (space(next) || matches!(next, b'>' | b'/'))).then_some(i)
    })
}

fn tag(html: &[u8]) -> Option<&[u8]> {
    let end = html.iter().take(2048).position(|&b| b == b'>')?;
    Some(&html[..=end])
}

fn attributes<'a>(tag: &'a [u8], key: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    tag.windows(key.len())
        .enumerate()
        .filter_map(move |(i, w)| {
            ((i == 0 || space(tag[i - 1])) && w.eq_ignore_ascii_case(key))
                .then_some(&tag[i + key.len()..])
        })
}

fn skip_space(mut s: &[u8]) -> &[u8] {
    while s.first().is_some_and(|&b| space(b)) {
        s = &s[1..];
    }
    s
}

fn attr<'a>(tag: &'a [u8], key: &'static [u8]) -> &'a [u8] {
    for tail in attributes(tag, key) {
        let Some(raw) = skip_space(tail).strip_prefix(b"=") else {
            continue;
        };
        let s = skip_space(raw);
        if let Some((&quote @ (b'"' | b'\''), rest)) = s.split_first() {
            return rest.split(|&c| c == quote).next().unwrap_or_default();
        }
        return s
            .split(|&c| space(c) || c == b'>')
            .next()
            .unwrap_or_default();
    }
    &[]
}

fn decoded(mut s: &[u8]) -> impl Iterator<Item = u8> + '_ {
    core::iter::from_fn(move || {
        let (&first, rest) = s.split_first()?;
        if first == b'&' {
            for (name, b) in [
                (&b"amp;"[..], b'&'),
                (b"quot;", b'"'),
                (b"#39;", b'\''),
                (b"lt;", b'<'),
                (b"gt;", b'>'),
            ] {
                if let Some(after) = rest.strip_prefix(name) {
                    s = after;
                    return Some(b);
                }
            }
        }
        s = rest;
        Some(first)
    })
}

fn login(name: &[u8]) -> bool {
    [
        &b"email"[..],
        b"user",
        b"login",
        b"ident",
        b"account",
        b"signin",
    ]
    .iter()
    .any(|part| {
        name.windows(part.len())
            .any(|w| w.eq_ignore_ascii_case(part))
    })
}

pub fn percent_encode(out: &mut Vec<u8>, bytes: impl Iterator<Item = u8>) -> Result<(), Error> {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for b in bytes {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            extend(out, &[b])?;
        } else {
            extend(out, &[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]])?;
        }
    }
    Ok(())
}

fn inputs(mut html: &[u8], mut end: usize, user: &[u8], pass: &[u8]) -> Result<Form, Error> {
    let mut form = Form::default();
    let mut have_user = false;
    while let Some(pos) = find(html, b"<input") {
        if pos >= end {
            break;
        }
        let Some(t) = tag(&html[pos..]) else { break };
        let offset = pos + t.len() - 1;
        html = &html[offset..];
        end = end.saturating_sub(offset);
        let name = attr(t, b"name");
        if name.is_empty() {
            continue;
        }
        let kind = attr(t, b"type");
        let is = |k: &[u8]| kind.eq_ignore_ascii_case(k);
        // None of the five decoded entities can create a login keyword.
        let (value, literal) = if is(b"password") {
            form.has_password = true;
            (pass, true)
        } else if !have_user && (kind.is_empty() || is(b"text") || is(b"email")) {
            have_user = true;
            form.found = is(b"email")
                || login(name)
                || login(attr(t, b"id"))
                || attr(t, b"autocomplete").eq_ignore_ascii_case(b"username");
            (user, true)
        } else if is(b"hidden") {
            (attr(t, b"value"), false)
        } else if (is(b"checkbox") || is(b"radio"))
            && attributes(t, b"checked").any(|tail| {
                tail.first()
                    .is_none_or(|&b| space(b) || matches!(b, b'=' | b'>' | b'/'))
            })
        {
            let v = attr(t, b"value");
            (if v.is_empty() { &b"on"[..] } else { v }, false)
        } else {
            continue;
        };
        if !form.body.is_empty() {
            extend(&mut form.body, b"&")?;
        }
        percent_encode(&mut form.body, decoded(name))?;
        extend(&mut form.body, b"=")?;
        if literal {
            percent_encode(&mut form.body, value.iter().copied())?;
        } else {
            percent_encode(&mut form.body, decoded(value))?;
        }
    }
    form.found |= form.has_password;
    Ok(form)
}

pub fn login_form(mut html: &[u8], user: &[u8], pass: &[u8]) -> Result<Form, Error> {
    let mut identity = Form::default();
    while let Some(pos) = find(html, b"<form") {
        html = &html[pos..];
        let Some(open) = tag(html) else { break };
        let end = find(html, b"</form").unwrap_or(html.len());
        let mut form = inputs(html, end, user, pass)?;
        if form.has_password || (form.found && !identity.found) {
            let action = attr(open, b"action");
            form.action.try_reserve_exact(action.len())?;
            form.action.extend(decoded(action));
            if form.has_password {
                return Ok(form);
            }
            identity = form;
        }
        html = &html[end..];
    }
    Ok(identity)
}
