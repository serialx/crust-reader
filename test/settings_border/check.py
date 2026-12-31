"""Guard the Settings family and the shared bodies it uses."""
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from family_border import OTHER, SAFE, SESSION, run

APP = "rust/crates/xp-ffi/src/app/"
CONFIG = dict(
    groups={
        SESSION: (APP + "settings", APP + "epub/children/text"),
        SAFE: ("rust/crates/crust-settings/src/", "rust/crates/crust-app/src/settings_widgets"),
        OTHER: (APP + "epub/option_popup/text_settings.rs", APP + "epub/text_preview.rs",
                "rust/crates/xp-ffi/src/ui_settings.rs", "rust/crates/xp-ui/src/settings/",
                "rust/crates/xp-ui/src/text_settings/",
                *("rust/crates/xp-ffi/src/settings/" + name + ".rs"
                  for name in ("actions", "folder_order", "folders", "table"))),
    },
    callers={"Settings", "BLE", "KO", "network modes", "Updates", "host fixtures", "File Transfer",
             "Sections", "dialog", "sleep", "Wi-Fi and network modes host fixtures",
             "Settings root and sections", "Settings sections", "Settings root", "BLE and dialog",
             "KO and File Transfer", "Device and Mac renderer"},
    # The BLE screen has its own state and was never a Settings member.
    excluded=("rust/crates/xp-ui/src/settings/ble.rs",),
    kernel_count=13,
    ceilings={
        SESSION: (153, 5, 16, 13, 92, 253),
        "broad": (191, 9, 24, 19, 97, 284),
        SAFE: (0, 0, 0, 0, 0, 0),
    },
)


if __name__ == "__main__":
    run(HERE, CONFIG)
