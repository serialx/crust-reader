#![forbid(unsafe_code)]
//! Text around the shaper: growing output, and source characters that read as tokens.

use crate::{list::List, tokens::starts_token};

/// UTF-8 text that grows, when there is memory.
pub type Bytes = List<u8>;

/// Appends `bytes`. False, without a change, when there is no memory.
#[must_use]
pub fn append(out: &mut Bytes, bytes: &[u8]) -> bool {
    if out.extend(bytes) {
        return true;
    }
    let needed = out.len().saturating_add(bytes.len());
    // Ask for room for more than this first, as the text goes on growing.
    (out.reserve(needed.saturating_add(needed / 2)) || out.reserve(needed)) && out.extend(bytes)
}

/// `text` as it is drawn: shaped by `shape`, which writes to its second argument and returns
/// whether it did, or else in visual order, or else as it is. Characters that would read as
/// tokens become U+FFFD first. The result is `text` itself or the content of `out`.
///
/// When there is no memory to replace a token character, the text ends before it: a glyph that
/// its author did not write must never be drawn.
pub fn visual<'a>(
    text: &'a [u8],
    out: &'a mut Bytes,
    has_run: impl FnOnce(&[u8]) -> bool,
    shape: impl FnOnce(&[u8], &mut Bytes) -> bool,
) -> &'a [u8] {
    let mut clean = Bytes::new();
    let mut source = text;
    if let Some(first) = token_at(text, 0) {
        if !replace_tokens(text, &mut clean) {
            source = text.get(..first).unwrap_or_default();
        }
    }
    let replaced = !clean.is_empty();
    let current: &[u8] = if replaced { &clean } else { source };
    // As in the C++ shaper, a NUL ends the text of a run.
    let run_text = current.split(|&byte| byte == 0).next().unwrap_or_default();
    if has_run(run_text) && shape(run_text, out) {
        return out;
    }
    if replaced {
        *out = clean;
        return out;
    }
    source
}

/// Where the next token character starts.
fn token_at(text: &[u8], from: usize) -> Option<usize> {
    let rest = text.get(from..)?;
    let at = rest
        .windows(4)
        .position(|window| window.first() >= Some(&0xF3) && starts_token(window))?;
    Some(from + at)
}

fn replace_tokens(text: &[u8], out: &mut Bytes) -> bool {
    if !out.reserve(text.len()) {
        return false;
    }
    let mut from = 0;
    while let Some(at) = token_at(text, from) {
        out.extend(text.get(from..at).unwrap_or_default());
        out.extend("\u{FFFD}".as_bytes());
        from = at + 4;
    }
    out.extend(text.get(from..).unwrap_or_default())
}
