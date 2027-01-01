//! Retain the failure site, never a stack dump, key material or application data.
//! The first word is the commit marker. Accept only complete, known records.
use core::fmt::Write;

const TAG: u32 = 0x4352_5301;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Cause {
    Panic = 1,
    Abort,
    Watchdog,
}

impl Cause {
    pub fn text(self) -> &'static core::ffi::CStr {
        match self {
            Self::Panic => c"Rust panic",
            Self::Abort => c"Application abort",
            Self::Watchdog => c"Watchdog timeout",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Record {
    pub cause: Cause,
    pub location: u32,
    pub line: u32,
}

impl Record {
    pub fn panic(file: &str, line: u32) -> Self {
        let location = file
            .bytes()
            .fold(0u32, |a, b| a.rotate_left(5) ^ u32::from(b));
        Self {
            cause: Cause::Panic,
            location,
            line,
        }
    }
    pub fn encode(self) -> [u32; 5] {
        let cause = self.cause as u32;
        let check = !(TAG ^ cause ^ self.location.rotate_left(9) ^ self.line);
        [TAG, cause, self.location, self.line, check]
    }
    pub fn decode(words: [u32; 5]) -> Option<Self> {
        let [_, code, location, line, _] = words;
        let cause = match code {
            1 => Cause::Panic,
            2 => Cause::Abort,
            3 => Cause::Watchdog,
            _ => return None,
        };
        let record = Self {
            cause,
            location,
            line,
        };
        (record.encode() == words).then_some(record)
    }

    pub fn report(&self, out: &mut [u8]) -> Option<usize> {
        struct Buf<'a>(&'a mut [u8], usize);
        impl Write for Buf<'_> {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                let end = self.1 + s.len();
                self.0
                    .get_mut(self.1..end)
                    .ok_or(core::fmt::Error)?
                    .copy_from_slice(s.as_bytes());
                self.1 = end;
                Ok(())
            }
        }
        let mut text = Buf(out, 0);
        writeln!(text, "Crust Reader\n{}", self.cause.text().to_str().ok()?).ok()?;
        match self.cause {
            Cause::Panic => {
                writeln!(text, "Source ID {:08x} line {}", self.location, self.line).ok()?
            }
            Cause::Abort => writeln!(text, "Return address 0x{:08x}", self.location).ok()?,
            Cause::Watchdog => (),
        }
        Some(text.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_incomplete_or_corrupt_record() {
        let expected = Record::panic("panel.rs", 123);
        let words = expected.encode();
        assert_eq!(Record::decode(words), Some(expected));
        for index in 0..words.len() {
            let mut bad = words;
            bad[index] ^= 0x1000;
            assert!(Record::decode(bad).is_none());
        }
        assert!(Record::decode([0; 5]).is_none());
        assert!(expected.report(&mut [0; 4]).is_none());
        let mut bytes = [0; 96];
        let size = expected.report(&mut bytes).unwrap();
        assert!(bytes[..size].ends_with(b"line 123\n"));
    }
}
