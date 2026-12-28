#![forbid(unsafe_code)]
//! A font change can correct the point size or clear the selected family.
//! A correction takes effect before the existing save and continuation.
//! The caller supplies name storage valid until the operation returns.
use super::{live::Settings, values::at};

pub struct Names {
    family: [u8; 32],
    menu: [u8; 128],
}
impl Names {
    pub const EMPTY: Self = Self {
        family: [0; 32],
        menu: [0; 128],
    };
}

/// The font loader consumes a sample at each decision. A correction never
/// writes into a name still in use by discovery or fallback.
pub struct Edit<'a> {
    settings: &'a Settings<'a>,
    names: &'a mut Names,
}

impl<'a> Edit<'a> {
    pub fn new(settings: &'a Settings<'a>, names: &'a mut Names) -> Self {
        Self { settings, names }
    }

    pub fn discover(&mut self, menu: bool) -> (&[u8], &[u8]) {
        self.settings
            .copy_name(at::sdFontFamilyName, &mut self.names.family);
        if menu {
            self.settings
                .copy_name(at::uiFontFamilyName, &mut self.names.menu);
        }
        (&self.names.family, &self.names.menu)
    }

    pub fn menu(&mut self) -> &[u8] {
        self.settings
            .copy_name(at::uiFontFamilyName, &mut self.names.menu);
        &self.names.menu
    }

    pub fn resume(&mut self) -> (&[u8], Correction<'a>) {
        self.settings
            .copy_name(at::sdFontFamilyName, &mut self.names.family);
        (&self.names.family, Correction(self.settings))
    }
}

#[derive(Clone, Copy)]
pub struct Correction<'a>(&'a Settings<'a>);
impl Correction<'_> {
    pub fn points(self) -> u8 {
        self.0.get(at::fontPointSize)
    }
    pub fn snap(self, points: u8) {
        self.0.set(at::fontPointSize, points)
    }
    pub fn clear(self) {
        self.0.replace_name(at::sdFontFamilyName, &[]);
    }
}
