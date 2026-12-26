#![forbid(unsafe_code)]
extern crate alloc;
use super::{
    directory::Directory,
    manifest::Manifest,
    platform::{self, File, Source},
};
use alloc::vec::Vec;
use core::ffi::CStr;

pub(super) const CHUNK: usize = if cfg!(all(target_arch = "riscv32", not(target_feature = "a"))) {
    512
} else {
    2048
};

pub(super) fn buffer(len: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).ok()?;
    buf.resize(len, 0);
    Some(buf)
}
pub(super) fn probe_heap(len: usize) -> Option<()> {
    Vec::<u8>::new().try_reserve_exact(len).ok()
}

#[derive(Clone, Copy)]
pub(super) enum Error {
    Index,
    Memory,
    Plain,
    Offset,
    Method,
    ManifestInflate,
    Scratch,
    Carry,
    Attribute,
    Hashes,
    Sizes,
    Stored,
    Manifest,
    Key,
    Missing,
    Shape,
    Iv,
    Setup,
    Stream,
    Read,
    Decrypt,
    Sink,
    Inflate,
}

impl Error {
    pub fn message(self) -> &'static CStr {
        match self {
            Self::Index => c"Cannot index protected container",
            Self::Memory => c"out of memory",
            Self::Plain => c"",
            Self::Offset => c"entry offset unavailable",
            Self::Method => c"failed to read encryption.xml",
            Self::ManifestInflate => c"manifest inflate out of memory",
            Self::Scratch => c"manifest scratch out of memory",
            Self::Carry => c"manifest carry out of memory",
            Self::Attribute => c"manifest attribute out of memory",
            Self::Hashes => c"manifest hashes out of memory",
            Self::Sizes => c"manifest sizes out of memory",
            Self::Stored => c"manifest stored hashes out of memory",
            Self::Manifest => c"encryption manifest unreadable",
            Self::Key => c"no content key",
            Self::Missing => c"entry not found",
            Self::Shape => c"entry size not AES-shaped",
            Self::Iv => c"entry IV read failed",
            Self::Setup => c"inflate setup failed",
            Self::Stream => c"insufficient memory for content stream",
            Self::Read => c"entry read failed",
            Self::Decrypt => c"content read failed",
            Self::Sink => c"content sink failed",
            Self::Inflate => c"inflate failed",
        }
    }
}

// The native Epub caller installs the BookKey result before checking the loan.
// The reader uses the same slot, owned and released with the index.
#[repr(C)]
#[derive(Default)]
pub(super) struct InstalledKey {
    pub bytes: [u8; 32],
    pub length: usize,
}

pub(in crate::app::epub::book_owner) struct Book {
    pub(super) directory: Directory,
    pub(super) manifest: Manifest,
    pub(super) key: InstalledKey,
    pub(super) source: Option<Source>,
}
impl Book {
    pub(super) fn scan(file: &File) -> Result<Self, Error> {
        let directory = Directory::scan(file).ok_or(Error::Index)?;
        Ok(Self {
            directory,
            manifest: Manifest::default(),
            key: InstalledKey::default(),
            source: None,
        })
    }
    pub(super) fn inspect(&mut self, file: &File) -> Result<(), Error> {
        let entry = self
            .directory
            .find(platform::hash(b"META-INF/encryption.xml"))
            .ok_or(Error::Plain)?;
        self.manifest.scan(file, entry)?;
        if self.manifest.encrypted.is_empty() {
            return Err(Error::Plain);
        }
        Ok(())
    }
    pub fn install(&mut self, key: &[u8]) {
        if matches!(key.len(), 16 | 32) {
            self.key.bytes[..key.len()].copy_from_slice(key);
            self.key.length = key.len();
        }
    }
    pub fn encrypted(&self, name: &[u8]) -> bool {
        self.manifest
            .encrypted
            .binary_search(&platform::hash(name))
            .is_ok()
    }
    pub fn size(&self, name: &[u8]) -> u32 {
        let hash = platform::hash(name);
        let sizes = &self.manifest.sizes;
        if let Some(&(_, n)) = sizes
            .get(sizes.partition_point(|v| v.0 < hash))
            .filter(|v| v.0 == hash)
        {
            return n;
        }
        self.directory.find(hash).map_or(0, |e| e.size)
    }
}
