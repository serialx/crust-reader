#![forbid(unsafe_code)]
//! STATE uses the original activity names. Legacy facts cannot distinguish
//! Bluetooth and the two OPDS visits, which all publish the same kind.
use core::ffi::CStr;

pub(super) enum Screen {
    Update(&'static CStr),
    Details,
    Transfer,
    #[cfg(feature = "usb-msc")]
    Usb,
    Calibre,
    Files,
    Library,
    Image,
    Bluetooth,
    Clock(crust_app::settings::clock::Screen),
    Settings,
    Menu(crust_app::settings::menu::Menu),
    ButtonRemap,
    KeyboardLayouts,
    Opds {
        editor: bool,
    },
    // The catalog shell kinds: OpdsBookBrowser, PluginCatalog and
    // PluginHubInstall.
    Catalog(u8),
}

impl Screen {
    pub(super) fn name(self) -> &'static CStr {
        match self {
            Self::Update(name) => name,
            Self::Details => c"Details",
            Self::Transfer => c"CrossPointWebServer",
            #[cfg(feature = "usb-msc")]
            Self::Usb => c"UsbDrive",
            Self::Calibre => c"CalibreConnect",
            Self::Files => c"FileBrowser",
            Self::Library => c"Library",
            Self::Image => c"BmpViewer",
            Self::Clock(crust_app::settings::clock::Screen::Menu) => c"ClockSettings",
            Self::Clock(crust_app::settings::clock::Screen::Timezone) => c"TimezonePicker",
            Self::Clock(crust_app::settings::clock::Screen::Sync) => c"ClockSync",
            Self::Bluetooth => c"BleSettings",
            Self::Menu(crust_app::settings::menu::Menu::Home) => c"HomeButtonSettings",
            Self::Menu(crust_app::settings::menu::Menu::Status) => c"StatusBarSettings",
            Self::Menu(crust_app::settings::menu::Menu::Language) => c"LanguageSelect",
            Self::Menu(crust_app::settings::menu::Menu::About) => c"About",
            Self::Settings => c"Settings",
            Self::ButtonRemap => c"ButtonRemap",
            Self::KeyboardLayouts => c"KeyboardLayouts",
            Self::Opds { editor: false } => c"OpdsServerList",
            Self::Opds { editor: true } => c"OpdsSettings",
            Self::Catalog(xp_ui::catalog::state::BROWSER) => c"OpdsBookBrowser",
            Self::Catalog(xp_ui::catalog::state::PLUGINS) => c"PluginCatalog",
            Self::Catalog(_) => c"PluginHubInstall",
        }
    }
}

#[test]
fn state_preserves_native_session_names() {
    for (screen, name) in [
        (Screen::Details, "Details"),
        (Screen::Transfer, "CrossPointWebServer"),
        (Screen::Calibre, "CalibreConnect"),
        (Screen::Files, "FileBrowser"),
        (Screen::Library, "Library"),
        (Screen::Image, "BmpViewer"),
        (Screen::Bluetooth, "BleSettings"),
        (Screen::Settings, "Settings"),
        (Screen::ButtonRemap, "ButtonRemap"),
        (Screen::KeyboardLayouts, "KeyboardLayouts"),
        (Screen::Opds { editor: false }, "OpdsServerList"),
        (Screen::Opds { editor: true }, "OpdsSettings"),
        (
            Screen::Catalog(xp_ui::catalog::state::BROWSER),
            "OpdsBookBrowser",
        ),
        (
            Screen::Catalog(xp_ui::catalog::state::PLUGINS),
            "PluginCatalog",
        ),
        (
            Screen::Catalog(xp_ui::catalog::state::HUB),
            "PluginHubInstall",
        ),
    ] {
        assert_eq!(screen.name().to_bytes(), name.as_bytes());
    }
}
