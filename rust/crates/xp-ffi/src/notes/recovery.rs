use super::File;

impl File {
    pub(super) fn recover(&mut self) -> bool {
        let size = self.size();
        if size == 0 {
            return true;
        }
        if !self.seek(size - 1) {
            return false;
        }
        // SAFETY: seek succeeded on the caller's open file.
        match unsafe { super::xp_notes_last(self) } {
            ..=-1 => return false,
            10 => return self.seek(size),
            _ => {}
        }
        let mut chunk = [0; 128];
        let mut start = size;
        while start > 0 {
            let n = start.min(chunk.len());
            start -= n;
            if !self.seek(start) || !self.read(&mut chunk[..n]) {
                return false;
            }
            if let Some(i) = chunk[..n].iter().rposition(|&b| b == b'\n') {
                start += i + 1;
                break;
            }
        }
        // A failed validation read also discards the tail in the original.
        if start < size && self.seek(start) && self.complete(size - start, &mut chunk) {
            // SAFETY: preserve the single-byte write overload after a complete object.
            self.seek(size) && unsafe { super::xp_notes_newline(self) }
        } else {
            self.truncate(start) && self.seek(start)
        }
    }

    fn complete(&mut self, mut left: usize, chunk: &mut [u8]) -> bool {
        enum State {
            Value,
            String,
            Escape,
            Complete,
        }
        let mut state = State::Value;
        let mut stack = [0; 8];
        let mut depth = 0;
        while left > 0 {
            let n = left.min(chunk.len());
            if !self.read(&mut chunk[..n]) {
                return false;
            }
            left -= n;
            for &c in &chunk[..n] {
                state = match state {
                    State::Complete if matches!(c, b' ' | b'\t' | b'\r') => State::Complete,
                    State::Complete => return false,
                    State::Escape => State::String,
                    State::String => match c {
                        b'"' => State::Value,
                        b'\\' => State::Escape,
                        0..=31 => return false,
                        _ => State::String,
                    },
                    State::Value if depth == 0 && c != b'{' => return false,
                    State::Value => match c {
                        b'"' => State::String,
                        b'{' | b'[' => {
                            let Some(slot) = stack.get_mut(depth) else {
                                return false;
                            };
                            *slot = if c == b'{' { b'}' } else { b']' };
                            depth += 1;
                            State::Value
                        }
                        b'}' | b']' => {
                            depth -= 1;
                            if stack[depth] != c {
                                return false;
                            }
                            if depth == 0 {
                                State::Complete
                            } else {
                                State::Value
                            }
                        }
                        0..=31 => return false,
                        _ => State::Value,
                    },
                }
            }
        }
        matches!(state, State::Complete)
    }
}
