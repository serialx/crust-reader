#![forbid(unsafe_code)]
//! Cover publication is synchronous. A failed allocation may be retried,
//! while an I/O error must leave the previous cover and setting in place.
use core::ffi::CStr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Cover {
    Copy,
    Convert,
    Overlay,
    OverlayPng,
}
impl Cover {
    pub(super) fn for_image(path: &[u8], overlay: bool) -> Option<Self> {
        let dot = path.iter().rposition(|&b| b == b'.')?;
        let ext = &path[dot + 1..];
        if ext.eq_ignore_ascii_case(b"jpg") || ext.eq_ignore_ascii_case(b"jpeg") {
            Some(Self::Convert)
        } else if ext.eq_ignore_ascii_case(b"bmp") {
            Some(if overlay { Self::Overlay } else { Self::Copy })
        } else if overlay && ext.eq_ignore_ascii_case(b"png") {
            Some(Self::OverlayPng)
        } else {
            None
        }
    }

    fn temporary(self) -> &'static CStr {
        match self {
            Self::Copy | Self::Convert => c"/sleep.bmp.tmp",
            Self::Overlay => c"/sleep-overlay.bmp.tmp",
            Self::OverlayPng => c"/sleep-overlay.png.tmp",
        }
    }

    fn destination(self) -> &'static CStr {
        match self {
            Self::Copy | Self::Convert => c"/sleep.bmp",
            Self::Overlay => c"/sleep-overlay.bmp",
            Self::OverlayPng => c"/sleep-overlay.png",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Error {
    Shortage,
    Io,
}

pub(super) trait Output {
    fn copy(&mut self, path: &[u8], dest: &CStr, temporary: &CStr) -> Result<(), Error>;
    fn convert(&mut self, path: &[u8]) -> Result<(), Error>;
    fn release_fonts(&mut self);
    fn invalidate(&mut self, dest: &CStr);
    fn custom_mode(&mut self);
    fn save_settings(&mut self);
}

impl Cover {
    pub(super) fn write(
        self,
        path: &[u8],
        bands: bool,
        out: &mut impl Output,
    ) -> Result<(), Error> {
        let dest = self.destination();
        let attempt = |out: &mut _| match self {
            Self::Convert => Output::convert(out, path),
            _ if path == dest.to_bytes() => Ok(()),
            _ => Output::copy(out, path, dest, self.temporary()),
        };
        match attempt(out) {
            Err(Error::Shortage) if bands => {
                out.release_fonts();
                attempt(out)?;
            }
            result => result?,
        }
        out.invalidate(dest);
        if matches!(self, Self::Copy | Self::Convert) {
            out.custom_mode();
        }
        out.save_settings();
        Ok(())
    }
}
