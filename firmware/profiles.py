"""Installed preview profiles. No bootloader or partition table is emitted."""
import json
from pathlib import Path
from dataclasses import dataclass


@dataclass(frozen=True)
class Board:
    device: str
    ceiling: int
    chip: str = "esp32s3"

    def guest_flags(self):
        flags = [f"-DCONFIG_IDF_TARGET_{self.chip.upper()}=1",
                 f"-DFREEINK_DEVICE_{self.device}=1", "-DBOARD_HAS_PSRAM"]
        if self.device not in {"STICKY", "ONEPAGE"}:
            flags.append("-DFREEINK_CAP_USB_MSC=1")
        return flags


BOARDS = {
    "sticky": Board("STICKY", 5463376),
    "ws397": Board("WS397", 5540720),
    "x4pro": Board("X4PRO", 5578960),
    "x4c": Board("X4CLASSIC", 5563504),
    "metalio_eink4": Board("METALIO_EINK4", 5554560),
    "papermono": Board("PAPERMONO", 5563040),
    "eego_a4": Board("EEGO_A4", 5559888),
    "picco": Board("PICCO", 5575472),
    "onepage": Board("ONEPAGE", 5636448, "esp32c61"),
}

def write_wiring(profile, out):
    """Only the selected GPIO tokens are moved. Duplicate claims fail in rustc."""
    values = json.loads(Path(__file__).with_name("wiring.json").read_text())[profile]
    lines = ["macro_rules! fact {"]
    for field, value in values.items():
        lines.append(f'    ("{field}") => {{ {value} }};')
    lines += ["}", "macro_rules! pin {"]
    for field, value in values.items():
        if isinstance(value, int) and 0 <= value <= 48:
            lines.append(f'    ($p:ident, "{field}") => {{ $p.GPIO{value} }};')
    lines += ["}", "#[allow(unused_macros)]", "macro_rules! optional_pin {"]
    for field, value in values.items():
        if isinstance(value, int) and -1 <= value <= 48:
            expr = "None" if value == -1 else f"Some(esp_hal::gpio::AnyPin::from($p.GPIO{value}))"
            lines.append(f'    ($p:ident, "{field}") => {{ {expr} }};')
    lines.append("}")
    path = out / "wiring.rs"
    text = "\n".join(lines) + "\n"
    if not path.exists() or path.read_text() != text:
        path.write_text(text)
