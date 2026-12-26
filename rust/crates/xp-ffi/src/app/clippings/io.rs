#![forbid(unsafe_code)]
#[derive(Clone, Copy)]
pub enum Mode {
    Read,
    Rewrite,
    Append,
    ReadWrite,
}

pub struct DirectoryError;

pub trait File {
    fn read(&mut self, bytes: &mut [u8]) -> i32;
    fn write(&mut self, bytes: &[u8]) -> usize;
    fn seek(&mut self, offset: u32) -> bool;
    fn seek_relative(&mut self, offset: u32) -> bool;
    fn position(&self) -> u32;
    fn available(&self) -> i32;
    fn size(&self) -> u32;
    fn truncate(&mut self, size: u32) -> bool;
    fn flush(&mut self);
    fn close(&mut self);
    fn identity(&self) -> (u64, u32) {
        (self.size().into(), 0)
    }
    fn is_directory(&self) -> bool;
    fn next(&mut self) -> Result<Option<Self>, DirectoryError>
    where
        Self: Sized;
    fn name(&self, out: &mut [u8]) -> usize;
}

// Implementations own HalFile-backed handles, closing each exactly once on Drop.
pub trait Io {
    type File: File;
    fn open(&self, path: &[u8], mode: Mode) -> Option<Self::File>;
    fn open_read(&self, path: &[u8]) -> Option<Self::File>;
    fn exists(&self, path: &[u8]) -> bool;
    fn checked_exists(&self, path: &[u8]) -> Result<bool, ()> {
        Ok(self.exists(path))
    }
    fn remove_tree(&self, _path: &[u8]) -> bool {
        false
    }
    fn mkdir(&self, path: &[u8]);
    fn remove(&self, path: &[u8]) -> bool;
    fn rename(&self, from: &[u8], to: &[u8]) -> bool;
    // Both paths include a trailing NUL so rollback needs no allocation.
    fn rename_prepared(&self, from: &[u8], to: &[u8]) -> bool {
        self.rename(&from[..from.len() - 1], &to[..to.len() - 1])
    }
    fn moved(&self, _from: &[u8], _to: &[u8], _old: &[u8], _new: &[u8]) {}
    fn path_hash(&self, path: &[u8]) -> u64;
    fn epoch_seconds(&self) -> i64;
    fn random(&self, out: &mut [u8]);
    fn log(&self, _severity: u8, _arguments: core::fmt::Arguments<'_>, _tail: &[&[u8]]) {}
}
