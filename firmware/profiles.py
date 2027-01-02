"""Installed preview profiles. No bootloader or partition table is emitted."""
import json
import re
import math
import hashlib
import struct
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

    # Keep the licensed vendor tables in the pinned SDK. The firmware uses
    # only the profile's original bytes. No C or C++ driver is linked.
    sdk = Path(__file__).resolve().parents[1] / "freeink-sdk/libs/hardware"
    if profile == "papermono":
        header = (sdk / "Imu/src/Bmi270ConfigFile.h").read_text()
        body = header.split("CONFIG_FILE[] = {")[1].split("};")[0]
        data = bytes(int(x, 16) for x in re.findall(r"0x[0-9a-fA-F]+", body))
        if len(data) != 8192:
            raise ValueError("unexpected BMI270 configuration length")
        (out / "bmi.bin").write_bytes(data)
    if profile == "eego_a4":
        header = (sdk / "InputManager/src/gsl/EegoA4GslFirmware.h").read_text()
        entries = [(int(k,16),int(v,16)) for k,v in re.findall(r"\{(0x[0-9a-fA-F]+), (0x[0-9a-fA-F]+)\}",header)]
        raw = b"".join(struct.pack("<II", *row) for row in entries)
        if hashlib.sha256(raw).hexdigest() != "076ac8cb283d055660f79f7ea0e10a33533563065d6866c095ad3e74537f3051":
            raise ValueError("unexpected GSLX680 program")
        (out / "gsl.bin").write_bytes(b"".join(struct.pack("<BI", *row) for row in entries))

    if profile in {"x4pro","x4c","eego_a4"}:
        kind, size = ("CW2015",64) if profile=="eego_a4" else ("CW2017",80)
        source=(sdk/"BatteryMonitor/src/BatteryMonitor.cpp").read_text()
        body=source.split(f"{kind}_BATINFO[{size}] = {{")[1].split("};")[0]
        table=bytes(int(x,16) for x in re.findall(r"0x[0-9a-fA-F]+",body))
        if len(table)!=size:
            raise ValueError(f"unexpected {kind} battery profile length")
        (out/"battery.bin").write_bytes(table)

    if profile in {"x4pro","picco","eego_a4"}:
        source=(sdk/"FrontlightManager/src/FrontlightManager.cpp").read_text()
        def array(pattern):
            body=source.split(pattern+" = {")[1].split("};")[0]
            return [int(x) for x in re.findall(r"\d+",re.sub(r"//.*","",body))]
        if profile=="x4pro":
            gamma=array("GAMMA_TABLE[101]")
            light=f"const GAMMA:[u16;101]={gamma};"
        elif profile=="picco":
            values=array("PICCO_FL_LUT[10][10][4]")
            steps=[9*(i/99)*math.sqrt(i/99) for i in range(100)]
            light=f"const LUT:[u8;400]={values}; const STEP:[f32;100]={steps};"
        else:
            offsets=[0.0]+[-5.8*math.log(i/100)/math.log(.85) for i in range(1,101)]
            light=f"const OFFSET:[f32;101]={offsets};"
        (out/"light.rs").write_text(light)
