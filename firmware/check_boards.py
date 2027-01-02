"""Compare the preview wiring used by Rust with the compiled SDK aggregates."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile

from profiles import BOARDS

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
HEADERS = ROOT / "freeink-sdk/libs/hardware/BoardConfig/include"
WIRING = HERE / "wiring.json"


def fields(header):
    # Read all nested aggregates, including defaults left out of initializers.
    structs = dict(re.findall(r"struct (\w+) \{(.*?)\n};", re.sub("//.*", "", header), re.S))
    def visit(name, prefix):
        for declaration in structs[name].split(";"):
            declaration = declaration.split("=")[0].strip()
            if not declaration or declaration == "const char* name":
                continue
            kind, names = declaration.split(None, 1)
            for field in names.split(","):
                path = prefix + field.strip()
                if kind in structs:
                    yield from visit(kind, path + ".")
                else:
                    yield path
    return list(visit("BoardProfile", ""))


def reference():
    header = (HEADERS / "BoardConfig.h").read_text()
    ini = (ROOT / "platformio.ini").read_text()
    names = fields(header)
    facts = header[:header.index("inline void holdPowerRails();")]
    facts = re.sub(r'^#include (?!\"PanelDrivers.h\").*$', "", facts, flags=re.M)
    facts = facts[:facts.index("#if FREEINK_DEVICE_STICKY\ninline HardwareSerial")] + facts[facts.index("// Physical device family"):]
    facts = "#include <cstdint>\n#include <cstdio>\n" + facts + "\n}\n"
    source = facts + "int main() {\nconst auto& p = BoardConfig::DEFAULT_DEVICE;\n"
    for field in names:
        source += f'printf("%.8g\\n", static_cast<double>(p.{field}));\n'
    source += "}\n"
    with tempfile.TemporaryDirectory() as temp:
        binary = Path(temp) / "facts"
        for name, board in BOARDS.items():
            section = ini.split(f"[env:{name}]\n")[1].split("\n[")[0]
            flags = board.guest_flags()
            if re.findall(r"^board_build\.mcu\s*=\s*(\w+)", section, re.M) != [board.chip]:
                raise ValueError(f"{name}: chip differs")
            if re.findall(r"-DFREEINK_DEVICE_\w+=1", section) != [flags[1]]:
                raise ValueError(f"{name}: device flag differs")
            if ("-DFREEINK_CAP_USB_MSC=1" in section) != ("-DFREEINK_CAP_USB_MSC=1" in flags):
                raise ValueError(f"{name}: USB drive capability differs")
            subprocess.run(["clang++", "-std=c++20", "-Wno-pragma-once-outside-header",
                            "-I", HEADERS, *flags, "-x", "c++", "-", "-o", binary],
                           input=source, text=True, check=True)
            values = subprocess.check_output([binary], text=True).splitlines()
            yield name, {k: json.loads(v) for k, v in zip(names, values, strict=True)}


def compare(expected, actual):
    if actual.keys() != expected.keys():
        raise ValueError("profile set differs")
    for profile, board in expected.items():
        other = actual[profile]
        for key in board.keys() | other.keys():
            if board.get(key) != other.get(key):
                raise ValueError(f"{profile}.{key}: SDK {board.get(key)}, Rust {other.get(key)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--print-reference", action="store_true")
    args = parser.parse_args()
    expected = dict(reference())
    if args.print_reference:
        print(json.dumps(expected, indent=2))
    else:
        actual = json.loads(WIRING.read_text())
        compare(expected, actual)
        for name, board in actual.items():
            print(name, len(board), "fields match")
            for field, value in board.items():
                changed = actual | {name: board | {field: value + 1}}
                try:
                    compare(expected, changed)
                except ValueError:
                    continue
                raise AssertionError(f"accepted a change to {name}.{field}")
