use super::{File, Lookup, Text};
use xp_core::utf8;

struct Writer<'a> {
    file: &'a mut File,
    buffer: [u8; 192],
    used: usize,
    good: bool,
}

impl Writer<'_> {
    fn flush(&mut self) {
        if self.used != 0 {
            self.good = self.file.write(&self.buffer[..self.used]);
            self.used = 0;
        }
    }
    fn put(&mut self, c: u8) {
        if self.good {
            self.buffer[self.used] = c;
            self.used += 1;
            if self.used == self.buffer.len() {
                self.flush();
            }
        }
    }
    fn raw(&mut self, text: &[u8]) {
        for &c in text {
            self.put(c);
        }
    }
    fn number(&mut self, mut value: u32) {
        let mut buf = [0; 10];
        let mut i = buf.len();
        loop {
            i -= 1;
            buf[i] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.raw(&buf[i..]);
    }
    fn field(&mut self, key: &[u8], text: Text, limit: usize) {
        self.raw(key);
        // SAFETY: these fields are the lookup views borrowed by xp_notes_append.
        let bytes = unsafe { text.bytes() }.unwrap_or_default();
        self.quoted(bytes, limit, limit);
    }
    fn quoted(&mut self, text: &[u8], max: usize, limit: usize) -> bool {
        const HEX: &[u8] = b"0123456789abcdef";
        self.put(b'"');
        let input = bounded(text, limit);
        let mut left = max;
        let mut pos = 0;
        while let Some(&c) = input.get(pos) {
            if c >= 128 {
                let Some(cp) = utf8::next(input, &mut pos) else {
                    break;
                };
                let mut buf = [0; 4];
                let n = utf8::encode(cp, &mut buf);
                if n > left {
                    self.put(b'"');
                    return true;
                }
                left -= n;
                self.raw(&buf[..n]);
                continue;
            }
            if left == 0 {
                break;
            }
            left -= 1;
            pos += 1;
            match c {
                b'"' | b'\\' => {
                    self.put(b'\\');
                    self.put(c);
                }
                0..=31 => {
                    self.raw(br"\u00");
                    self.put(HEX[(c >> 4) as usize]);
                    self.put(HEX[(c & 15) as usize]);
                }
                _ => self.put(c),
            }
        }
        self.put(b'"');
        pos < text.len()
    }
}

fn bounded(bytes: &[u8], limit: usize) -> &[u8] {
    if bytes.len() <= limit {
        bytes
    } else {
        &bytes[..utf8::safe_truncate(&bytes[..limit])]
    }
}

fn definition_limit(text: &[u8]) -> usize {
    let input = bounded(text, 2048);
    if input.len() == text.len() {
        return input.len();
    }
    let half = input.len() / 2;
    let tail = &input[half..];
    tail.iter()
        .rposition(|&c| c == b'\n')
        .or_else(|| tail.iter().rposition(|c| matches!(c, b' ' | b'\r' | b'\t')))
        .map_or(input.len(), |i| half + i)
}

pub(super) fn write(file: &mut File, l: &Lookup, definition: &[u8], truncated: bool) -> bool {
    let mut id = [0; 33];
    // SAFETY: the native formatter fills exactly 32 hex digits and a terminator.
    let timestamp = unsafe { super::xp_notes_id(&mut id) };
    let mut w = Writer {
        file,
        buffer: [0; 192],
        used: 0,
        good: true,
    };
    w.raw(br#"{"v":1,"id":""#);
    w.raw(&id[..32]);
    w.raw(br#"","timestamp":"#);
    if timestamp > 0 {
        w.number(timestamp as u32);
    } else {
        w.raw(b"null");
    }
    w.field(br#","word":"#, l.word, 160);
    w.field(br#","headword":"#, l.headword, 160);
    w.raw(br#","definition":"#);
    let cut = w.quoted(definition, 2048, definition_limit(definition));
    w.raw(br#","definition_truncated":"#);
    w.raw(if truncated || cut { b"true" } else { b"false" });
    w.field(br#","title":"#, l.title, 256);
    w.field(br#","author":"#, l.author, 160);
    w.field(br#","series":"#, l.series, 160);
    w.raw(br#","series_index":"#);
    if l.index.is_finite() {
        let mut number = [0; 32];
        // SAFETY: snprintf is bounded to the array and returns the stored length.
        let n = unsafe { super::xp_notes_index(l.index, &mut number) };
        w.raw(&number[..n.min(number.len())]);
    } else {
        w.raw(b"null");
    }
    w.field(br#","chapter":"#, l.chapter, 160);
    w.raw(br#","page":"#);
    w.number(l.page.into());
    w.raw(br#","spine":"#);
    w.number(l.spine.into());
    w.raw(br#","start_offset":"#);
    if l.offset == u32::MAX {
        w.raw(b"null");
    } else {
        w.number(l.offset);
    }
    w.raw(b"}\n");
    w.flush();
    w.good
}
