//! STATE uses the original activity names. Legacy facts cannot distinguish
//! Bluetooth and the two OPDS visits, which all publish the same kind.
use core::ffi::CStr;

pub(super) enum Screen {
    Files,
    Library,
    Image,
    Bluetooth,
    Settings,
    Opds { editor: bool },
}

impl Screen {
    pub(super) fn name(self) -> &'static CStr {
        match self {
            Self::Files => c"FileBrowser",
            Self::Library => c"Library",
            Self::Image => c"BmpViewer",
            Self::Bluetooth => c"BleSettings",
            Self::Settings => c"Settings",
            Self::Opds { editor: false } => c"OpdsServerList",
            Self::Opds { editor: true } => c"OpdsSettings",
        }
    }
}

#[test]
fn state_preserves_native_session_names() {
    for (screen, name) in [
        (Screen::Files, "FileBrowser"),
        (Screen::Library, "Library"),
        (Screen::Image, "BmpViewer"),
        (Screen::Bluetooth, "BleSettings"),
        (Screen::Settings, "Settings"),
        (Screen::Opds { editor: false }, "OpdsServerList"),
        (Screen::Opds { editor: true }, "OpdsSettings"),
    ] {
        assert_eq!(screen.name().to_bytes(), name.as_bytes());
    }
}
