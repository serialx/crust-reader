#![forbid(unsafe_code)]
//! The hash is supplied by the existing native_path_hash leaf. It depends on
//! both the standard library and size_t. A path on the card need not be UTF-8.
use super::{Paint, Refused, Screen};
use core::{
    ffi::CStr,
    fmt::{self, Write},
};

pub struct Paths {
    final_name: [u8; 44],
    temporary: [u8; 48],
}

struct Bytes<'a>(&'a mut [u8]);
impl Write for Bytes<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let dest = self.0.split_off_mut(..text.len()).ok_or(fmt::Error)?;
        dest.copy_from_slice(text.as_bytes());
        Ok(())
    }
}

impl Paths {
    pub fn final_name(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.final_name).unwrap()
    }

    pub fn temporary(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.temporary).unwrap()
    }

    // Key formatting and conversion must not share the draw frame.
    #[inline(never)]
    pub fn make(
        path: &CStr,
        identity: (usize, u32),
        screen: Screen,
        original: bool,
        native: bool,
        tag: &str,
        hash: impl FnOnce(&[u8]) -> u64,
    ) -> Paint<Self> {
        let path = path.to_bytes();
        if path.len() > 255 + b"/.sleep/".len() {
            return Err(Refused);
        }
        let mut key = super::Vec::new();
        let capacity = path.len() + 80;
        key.try_reserve_exact(capacity).map_err(|_| Refused)?;
        key.extend_from_slice(path);
        key.resize(capacity, 0);
        let mut suffix = Bytes(&mut key[path.len()..]);
        write!(
            suffix,
            "|{}|{}|{}x{}|{}{}{}{}",
            identity.0,
            identity.1,
            screen.width,
            screen.height,
            if screen.crop { "c" } else { "f" },
            if original { "|t" } else { "" },
            if original { tag } else { "" },
            if native { "|n" } else { "" }
        )
        .map_err(|_| Refused)?;
        if suffix.0.is_empty() {
            return Err(Refused);
        }
        let len = capacity - suffix.0.len();
        let digest = hash(&key[..len]);
        Self::named(digest, "bmp")
    }

    pub fn named(digest: u64, ext: &str) -> Paint<Self> {
        let mut paths = Self {
            final_name: [0; 44],
            temporary: [0; 48],
        };
        write!(
            Bytes(&mut paths.final_name),
            "/.crosspoint/sleep_{digest}.{ext}"
        )
        .map_err(|_| Refused)?;
        let n = paths.final_name().to_bytes().len();
        paths.temporary[..n].copy_from_slice(&paths.final_name[..n]);
        paths.temporary[n..n + 4].copy_from_slice(b".tmp");
        Ok(paths)
    }
}
