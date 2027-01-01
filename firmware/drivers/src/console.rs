//! The release profile has one line command. Control builds use the
//! product's separate parser, including its timeout and hold semantics.

#[derive(Default)]
pub struct ScreenshotLine {
    bytes: [u8; 32],
    n: usize,
}

impl ScreenshotLine {
    pub fn push(&mut self, byte: u8) -> bool {
        if byte != b'\n' {
            if let Some(slot) = self.bytes.get_mut(self.n) {
                *slot = byte;
                self.n += 1;
            } else {
                self.n = self.bytes.len() + 1;
            }
            return false;
        }
        let n = core::mem::take(&mut self.n);
        self.bytes
            .get(..n)
            .and_then(|line| line.strip_prefix(b"CMD:"))
            .is_some_and(|cmd| cmd.trim_ascii() == b"SCREENSHOT")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_partial_and_overlong_lines_and_resume_on_newline() {
        let mut line = ScreenshotLine::default();
        let mut commands = 0;
        for &byte in b"SCREENSHOT\nCMD:SCREEN\nCMD: SCREENSHOT\r\nCMD:SCREENSHOT plus\nCMD:                                  SCREENSHOT\nCMD:SCREENSHOT\nCMD:SCREENSHOT" {
            commands += usize::from(line.push(byte));
        }
        assert_eq!(commands, 2);
        assert!(line.push(b'\n'));
        assert!(!line.push(b'\n'));
    }
}
