"""Bind the shipping keyboard to a checked single-thread owner on the Mac."""
from pathlib import Path
import re
import subprocess

SOURCE = Path(__file__).resolve().parents[3] / "src/activities/util"


def layout(archive):
    # keyboard/replay.rs casts the owner directly to app::scene::shown_list::Slot.
    # Inspect the very archive we link. Multiple compilation units may describe it.
    dump = subprocess.check_output(["dwarfdump", "--name", "Slot", "--show-parents", archive], text=True)
    sizes = set()
    for unit in dump.split("DW_TAG_compile_unit"):
        names = re.findall(r'DW_AT_name\s+\("([^"]+)"\)', unit)
        if names[-5:] != ["xp_ffi", "app", "scene", "shown_list", "Slot"]:
            continue
        fields = dict(re.findall(r"DW_AT_(byte_size|alignment)\s+\((\w+)\)", unit))
        sizes.add((int(fields["byte_size"], 0), int(fields["alignment"], 0)))
    if len(sizes) != 1:
        raise ValueError(f"expected one shown_list::Slot layout in {archive}, got {sizes}")
    return sizes.pop()


def build(kit, flags, out, archive):
    size, align = layout(archive)
    print(f"Rust keyboard slot {size}/{align}", flush=True)
    # The C3 owner has an inline FreeRTOS mutex and asserts 52 bytes in its
    # destructor. Keep all other definitions, including launch and release.
    header = (SOURCE / "KeyboardEntryActivity.h").read_text()
    body = (SOURCE / "KeyboardEntryActivity.cpp").read_text()
    prefix = header[:header.index("class KeyboardHardware {")]
    includes = body[body.index("#include <BoardConfig.h>"):body.index("KeyboardHardware::~KeyboardHardware()")]
    code = body[body.index("namespace fui = freeink::ui;"):]
    path = out / "keyboard.inc"
    text = prefix + includes + '#include "keyboard_owner.h"\n' + code
    if not path.exists() or path.read_text() != text:
        path.write_text(text)
    extra = [f"-I{out}", f"-I{SOURCE}", f"-I{kit.NATIVE}", f"-DSLOT_SIZE={size}", f"-DSLOT_ALIGN={align}"]
    return kit.compile_object([*flags, *extra], kit.NATIVE / "keyboard.cpp", out)


def check(probe):
    result = subprocess.run([probe, "keyboard-slot-test"], stdout=subprocess.PIPE, text=True)
    expected = ["call keyboard.lock", "call keyboard.unlock", "call keyboard.forget", "call keyboard.release",
                "stop narrow keyboard history"]
    if result.returncode != 86 or result.stdout.splitlines()[-len(expected):] != expected:
        raise ValueError(f"keyboard slot test returned {result.returncode}: {result.stdout[-300:]}")
    print("keyboard owner:", *expected, "exit 86")
