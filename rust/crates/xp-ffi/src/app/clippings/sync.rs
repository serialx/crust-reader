#![forbid(unsafe_code)]
use super::{
    append,
    io::{File, Io, Mode},
    record::{Record, TEXT_MAX},
    transaction::Change,
    Store,
};

// One fixed-width deletion, including the trailing NUL. No handle survives
// the call to the transport. Only the caller's offset advances across opens.
type Deletion = [u8; 65];
const WIDTH: u32 = core::mem::size_of::<Deletion>() as u32;

struct Journal<'a, F>(&'a mut F);

enum ReadError {
    Position,
    Record,
}

impl<'a, F: File> Journal<'a, F> {
    fn recover(file: &'a mut F, io: &impl Io) -> Option<Self> {
        let size = file.size();
        let tail = size % WIDTH;
        if tail != 0 && !file.truncate(size - tail) {
            io.log(
                1,
                format_args!("Failed to recover clipping deletion journal"),
                &[],
            );
            return None;
        }
        Some(Self(file))
    }

    fn next(
        &mut self,
        offset: &mut u32,
        out: &mut Deletion,
        live: impl Fn(&[u8]) -> bool,
    ) -> Result<(), ReadError> {
        let file = &mut self.0;
        if !offset.is_multiple_of(WIDTH) || !file.seek(*offset) {
            return Err(ReadError::Position);
        }
        while *offset < file.size() {
            if file.read(out) != WIDTH as i32 {
                return Err(ReadError::Record);
            }
            *offset += WIDTH;
            out[WIDTH as usize - 1] = 0;
            if !live(id(out)) {
                return Ok(());
            }
        }
        out[0] = 0;
        Ok(())
    }
}

fn id(bytes: &Deletion) -> &[u8] {
    &bytes[..bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len())]
}

impl<I: Io, const B: usize> Store<I, B> {
    pub fn remove(&mut self, index: usize) -> bool {
        if !self.queue_remove(index) {
            return false;
        }
        let Ok(pending) = self.prepare_remove(index) else {
            return false;
        };
        let Ok(written) = self.persist(pending, None) else {
            return false;
        };
        self.publish_clean(written);
        true
    }

    // Journal I/O precedes dirty state and offset allocation, including on failure.
    pub(crate) fn queue_remove(&self, index: usize) -> bool {
        if !self.loaded || index >= self.count {
            return false;
        }
        if self.index.slot(index).id[0] != 0 {
            let Ok(path) = append(&[&self.path, b".deleted"]) else {
                return false;
            };
            let mut file = self.io.open(&path, Mode::Append);
            let Some(Journal(journal)) = file.as_mut().and_then(|f| Journal::recover(f, &self.io))
            else {
                self.error(
                    format_args!("Failed to open clipping deletion journal"),
                    &[],
                );
                return false;
            };
            let original = journal.size();
            if journal.write(&self.index.slot(index).id) != WIDTH as usize {
                if !journal.truncate(original) {
                    self.error(
                        format_args!("Failed to roll back clipping deletion journal"),
                        &[],
                    );
                }
                self.error(format_args!("Failed to queue clipping deletion"), &[]);
                return false;
            }
            journal.flush();
        }
        true
    }

    pub(crate) fn prepare_remove(
        &mut self,
        index: usize,
    ) -> super::Result<super::transaction::Pending> {
        if !self.loaded || index >= self.count {
            return Err(());
        }
        self.dirty = true;
        self.prepare_write(Change::Remove(index), None)
    }

    pub fn prepare_sync(&mut self) -> bool {
        for index in 0..self.count {
            let row = self.index.slot_mut(index);
            if row.id[0] != 0 {
                continue;
            }
            let mut bytes = [0; 16];
            self.io.random(&mut bytes);
            for (i, byte) in bytes.into_iter().enumerate() {
                row.id[i * 2] = b"0123456789abcdef"[(byte >> 4) as usize];
                row.id[i * 2 + 1] = b"0123456789abcdef"[(byte & 15) as usize];
            }
            row.id[32] = 0;
            self.dirty = true;
        }
        self.save()
    }

    pub fn finish_uploads(&mut self) -> bool {
        for index in 0..self.count {
            let row = self.index.slot_mut(index);
            if row.pending == 0 {
                continue;
            }
            row.pending = 0;
            self.dirty = true;
        }
        self.save()
    }

    pub fn next_deletion(&self, offset: &mut u32, out: &mut [u8; 65]) -> bool {
        out[0] = 0;
        let Ok(path) = append(&[&self.path, b".deleted"]) else {
            return false;
        };
        if !self.io.exists(&path) {
            return true;
        }
        let Some(mut journal) = self.io.open(&path, Mode::ReadWrite) else {
            return false;
        };
        let Some(mut cursor) = Journal::recover(&mut journal, &self.io) else {
            return false;
        };
        match cursor.next(offset, out, |deleted| {
            (0..self.count).any(|i| id(&self.index.slot(i).id) == deleted)
        }) {
            Ok(()) => return true,
            Err(ReadError::Position) => {
                self.error(format_args!("Invalid clipping deletion journal"), &[])
            }
            Err(ReadError::Record) => {
                self.error(format_args!("Failed to read clipping deletion"), &[])
            }
        }
        false
    }

    pub fn finish_deletions(&self) -> bool {
        let Ok(path) = append(&[&self.path, b".deleted"]) else {
            return false;
        };
        let ok = !self.io.exists(&path) || self.io.remove(&path);
        if !ok {
            self.error(format_args!("Failed to clear acknowledged deletions"), &[]);
        }
        ok
    }

    pub fn apply_remote(&mut self, row: Record, text: &[u8], deleted: bool) -> bool {
        if !self.loaded || (!deleted && text.len() > TEXT_MAX) {
            return false;
        }
        let found = (0..self.count).find(|&i| id(&self.index.slot(i).id) == id(&row.id));
        let change = match found {
            None => {
                if deleted {
                    return true;
                }
                if self.count >= B * 16 || !self.reserve(self.count + 1) {
                    self.error(format_args!("Remote clipping exceeds local capacity"), &[]);
                    return false;
                }
                Change::Insert(row)
            }
            Some(index) => {
                let previous = self.index.slot(index);
                if !deleted && previous.revision == row.revision && previous.pending == 0 {
                    return true;
                }
                if deleted {
                    Change::Remove(index)
                } else {
                    Change::Replace(index, row)
                }
            }
        };
        self.rewrite(change, (!deleted).then_some(text)).is_ok()
    }
}
