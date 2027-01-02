#!/usr/bin/env python3
"""Replay the DEV81 reading walk on clean FAT32 and four damaged directories."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import struct
import subprocess
import sys
import tempfile

import card_check
from card_dates import dates, differences
from cases import GDB, HERE, IDENTITY, ROOT, SCREENS

sys.path.insert(0, str(SCREENS))
from lane_kit.B.E.fat35 import image_files
import receipts

CASES = ("clean", "repeated", "unattached", "duplicate", "external")
STATE = "/.crosspoint/state.json"
BOOK = "/dev81/test_kerning_ligature.epub"
PNG = "/dev81/test_png_images.epub"
SIBLING = b"A second entry with a different payload."


def encode(obj):
    return json.dumps(obj, separators=(",", ":")).encode()


def state(reader):
    return encode(dict(openEpubPath="", sleepLcgCount=0, sleepLcgState=0, sleepOverlayLcgCount=0,
                       sleepOverlayLcgState=0, readerActivityLoadCount=0, lastSleepFromReader=reader,
                       showBootScreen=True))


def checksum(short):
    value = 0
    for byte in short:
        value = (((value & 1) << 7) + (value >> 1) + byte) & 255
    return value


def prepare(case, cli, folder):
    # Stage the public fixtures on a new disk. The size of each state and
    # the order of the short and long records matter to the incident.
    settings = json.loads((SCREENS / "screens.json").read_bytes())["settings"]
    files = {
        "/.crosspoint/recent.json": encode(dict(books=[dict(title="Kerning", path=BOOK, author="Oracle",
                                                           coverBmpPath="")])),
        "/.crosspoint/settings.json": encode(dict(settings, orientation=0, screenInverted=0)),
        STATE: state(False),
        "/A/first.txt": b"First",
        "/dev81/Folder/One.txt": b"Public DEV81 fixture.\n",
        "/dev81/Oracle.xtc": runpy.run_path(str(ROOT / "test/xtc_diff/generate.py"))["book"](1, 480, 800),
        "/dev81/other.bin": bytes(range(16)),
    }
    if case in ("repeated", "duplicate"):
        files["/.crosspoint/zz.json"] = state(True)
    if case == "external":
        files["/dev81/zz_second_book.epub"] = SIBLING
    for name in ("test_kerning_ligature.epub", "test_png_images.epub"):
        files["/dev81/" + name] = (ROOT / "test/epubs" / name).read_bytes()
    assets = folder / "seed"
    for name, data in files.items():
        target = assets / name[1:]
        target.parent.mkdir(exist_ok=True, parents=True)
        target.write_bytes(data)
    image = folder / "seed.img"
    subprocess.run([cli, "sd", "new", image], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([cli, "sd", "put", image, *sorted(assets.iterdir())], check=True, stdout=subprocess.DEVNULL)
    protected = deform(case, image) if case != "clean" else (0, b"")
    return image, protected


def deform(case, image):
    # Only called on the just-created fixture. No device or caller-selected
    # card image is accepted by this command.
    with image.open("r+b") as f:
        start, _ = card_check.partition(f)
        f.seek(start)
        boot = f.read(512)
        size = boot[13] * 512
        data = start + 512 * (int.from_bytes(boot[14:16], "little") + boot[16] * int.from_bytes(boot[36:40], "little"))
        f.seek(data)
        root = f.read(512)
        if root[64:70] != b"CROSSP" or any(root[320:]):
            raise ValueError("unexpected fixture root")
        if case == "unattached":
            # Two old long names, a deleted short record and a live name.
            # The first pair occupies the last two slots of its sector.
            slots = bytearray()
            for name in (".qa3484-preserve", ".qa3109-preserve"):
                text = (name + "\0").encode("utf-16le").ljust(52, b"\xff")
                for order, part in [(0x42, text[26:]), (1, text[:26])]:
                    slots += struct.pack("<B10sBBB12sH4s", order, part[:10], 15, 0, len(slots) // 32 // 2,
                                         part[10:22], 0, part[22:])
            deleted = b"\xe5" + bytes(31)
            f.seek(data)
            f.write(root[:32] + deleted * 13 + slots + deleted + root[32:])
            return data + 14 * 32, bytes(slots)
        if case == "external":
            if root[192:197] != b"DEV81":
                raise ValueError("missing DEV81")
            directory = data + size * (int.from_bytes(root[218:220], "little") - 2)
            f.seek(directory + 11 * 32)
            original, other = f.read(96), bytearray(f.read(96))
            if original[64:75] != b"TEST_P~1EPU" or other[64:66] != b"ZZ":
                raise ValueError("unexpected fixture books")
            other[:64] = original[:64]
            other[13] = other[45] = checksum(other[64:75])
            offset = directory + 14 * 32
            f.seek(offset)
            f.write(other)
            return offset, bytes(other)
        directory = data + size * (int.from_bytes(root[90:92], "little") - 2)
        f.seek(directory + 6 * 32)
        live, hidden = bytearray(f.read(64)), bytearray(f.read(64))
        if live[32:43] != b"STATE~1 JSO" or hidden[32:34] != b"ZZ":
            raise ValueError("unexpected fixture order")
        hidden[:43] = live[:43]
        live[38] = ord("2")
        live[13] = checksum(live[32:43])
        f.seek(directory + 6 * 32)
        if case == "duplicate":
            f.write(hidden + live)
            return directory + 8 * 32, bytes(live)
        protected = bytes(hidden[:32] + hidden)
        f.write(protected + live)
        return directory + 6 * 32, protected


def report(image, path, product=False):
    status = card_check.check(image)
    log = status.stdout + status.stderr
    path.write_text(log)
    warnings = []
    for line in log.splitlines():
        if line.startswith("Warning: Invalid long filename entry for "):
            warnings.append(line)
        elif product and line.startswith("Warning: Free space in FSInfo block"):
            # SdFat does not update FSInfo. This is only allowed on the reference.
            continue
        elif line.startswith("Warning:") and not re.match(r"Warning: \d+ files, \d+ KiB free", line):
            raise ValueError(f"new filesystem problem in {path}")
    if status.returncode not in (0, 206) or (status.returncode and not warnings and
            not (product and "Warning: Free space in FSInfo block" in log)):
        raise ValueError(f"unexpected checker result in {path}")
    return warnings


def inventory(image, case, after_product=False):
    # The incident has two entries. Product enumeration returns both, but
    # download by name skips the first. Check its bytes independently.
    items = list(image_files(image))
    if case == "repeated":
        entries = [row for row in items if row[0] == STATE]
        if len(entries) != 2 or entries[0][1] != state(True):
            raise ValueError("the hidden state changed or a working entry was lost")
        items.remove(entries[0])
    if case in ("duplicate", "external"):
        key, payload = (PNG, SIBLING) if case == "external" else (STATE, state(False))
        entries = [row for row in items if row[0] == key]
        if case == "duplicate" and after_product:
            if len(entries) != 1:
                raise ValueError("expected the product's rollback to delete the second state")
        else:
            if len(entries) != 2 or entries[1][1] != payload:
                raise ValueError("the second entry was changed or removed")
            items.remove(entries[1])
    files = {}
    for name, data, _ in items:
        if name in files:
            raise ValueError("unexpected duplicate")
        if name.endswith("/reading_sessions.jsonl"):
            data = re.sub(rb'"(start|secs)":\d+', rb'"\1":0', data)
        files[name] = hashlib.sha256(data).hexdigest()
    return files


def check_dates(reference, current, case, seed):
    if case == "duplicate":
        # The product deletes the second entry during its failed save.
        # We preserve it, including its dates, and update the active entry.
        current = current.copy()
        if len(current[STATE]) != 2 or current[STATE][1:] != seed[STATE][1:]:
            raise ValueError("the untouched duplicate has changed dates")
        current[STATE] = current[STATE][:1]
    if changed := differences(reference, current):
        raise ValueError(f"different directory timestamps in {case}: {changed}")


def steps():
    # One serial state reply per stop. Leave reading time before the turn
    # so that both emulators pass the threshold for a logged session.
    reader, menu, browser = "EpubReader", "EpubReaderMenu", "FileBrowser"
    stops = [
        ("Home", "-d"), (browser, "cdcdd"), (reader, "cfff"),
        (menu, "c"), ("EpubReaderChapterSelection", "c"), (menu, "b"), (reader, "b"),
        (browser, "B"), (reader, "c"), (browser, "Bu"), ("XtcReader", "cff"),
        (browser, "B"), ("XtcReader", "c"), (browser, "Bdd"), (reader, "cff"),
        (browser, "Bb"), ("Home", "b"),
    ]
    keys = dict(c="CONFIRM", d="DOWN", u="UP", b="BACK", f="PAGE_FORWARD")
    script = ["wait-log:Entering activity: Home", "wait-log:Home bands=", "wait-quiet:1"]
    commands, expected = {}, {}

    def command(operation, event, arg=""):
        number = len(commands) + 1
        mark = f"serial-{number}"
        commands[mark] = f"CMD:{operation} {number}{arg}\n".encode()
        script.extend(["mark:" + mark, f"wait-log:id={number} .*event=({event}|ERROR)"])
        return number

    for activity, sequence in stops:
        for i, key in enumerate(sequence):
            if key != "-":
                command("PRESS", "INPUT_DONE", f" {keys[key.lower()]} {1200 if key == 'B' else 80}")
                # The display can be quiet while the EPUB loads. STATE
                # reports an unavailable snapshot until the render ends.
                if activity == reader and key == "c":
                    script.append("wait-log:Rendered page in")
                script.append("wait-quiet:2")
            if i == 1 and key == "f":
                script.append("wait:18")
            expected[command("STATE", "STATE")] = activity
            script.append(f"shot:stop-{len(expected):02d}")
    return script, commands, expected


def replay(emulator, folder, build, image, failed_save):
    script, commands, expected = steps()
    (folder / "steps").write_text("\n".join(script) + "\n")
    qemu = Path(emulator["qemu"])
    # Same FIFO as test/ui_screens/control_state.py. Run only public
    # fixtures, with no attached reader and no serial device on the host.
    with receipts.slot(range(1, 5)), tempfile.TemporaryDirectory() as tmp:
        pipe = Path(tmp) / "console"
        os.mkfifo(pipe)
        wrapper = Path(tmp) / qemu.name
        wrapper.write_text(f'#!/bin/sh\nexec "{qemu}" -L "{qemu.parent.parent}/share/qemu" "$@" < "{pipe}"\n')
        wrapper.chmod(0o755)
        args = [emulator["cli"], "run", build, "--machine", "x3", "--qemu", tmp, "--sleep", "off",
                "--rtc", "2026-01-01T09:00:00", "--out", folder / "run", "--script", folder / "steps",
                "--timeout", "90", "--sd", image, "--sd-in-place"]
        with os.fdopen(os.open(pipe, os.O_RDWR), "wb", buffering=0) as writer, \
                subprocess.Popen(args, stdout=subprocess.PIPE) as process:
            try:
                for row in process.stdout:
                    command = commands.get(json.loads(row).get("name"))
                    if command:
                        writer.write(command)
                if process.wait(timeout=10):
                    raise ValueError(f"emulator failed in {folder}")
            finally:
                process.kill()
    actual = {}
    failures = 0
    for row in (folder / "run/console.jsonl").read_text().splitlines():
        line = json.loads(row)["line"]
        if "[ERR] [PERSIST]" in line:
            failures += 1
        elif "[ERR]" in line or "event=ERROR" in line:
            raise ValueError(f"firmware reported an error in {folder}")
        if "[CTL]" in line and "event=STATE" in line:
            fields = dict(x.split("=", 1) for x in line.split() if "=" in x)
            actual[int(fields["id"])] = fields["activity"]
    if failures != int(failed_save):
        raise ValueError(f"unexpected number of PERSIST errors in {folder}: {failures}")
    if actual != expected:
        raise ValueError(f"walk diverged in {folder}")


def run(case, args, emulator):
    folder = args.out / case
    folder.mkdir(parents=True)
    seed, (offset, protected) = prepare(case, emulator["cli"], folder)
    baseline = report(seed, folder / "before.txt")
    if len(baseline) != int(case in ("repeated", "unattached")):
        raise ValueError("did not reproduce the expected initial directory")
    initial = inventory(seed, case)
    for side, build in [("product", args.product), ("board", args.build)]:
        target = folder / side
        target.mkdir()
        image = target / "card.img"
        subprocess.run(["cp", "-c", seed, image], check=True)
        failed_save = side == "product" and case == "duplicate"
        replay(emulator, target, build, image, failed_save)
        if report(image, target / "after.txt", side == "product") != baseline:
            raise ValueError("the filesystem findings changed")
        with image.open("rb") as card:
            card.seek(offset)
            if not failed_save and card.read(len(protected)) != protected:
                raise ValueError("inherited directory records changed")
        files = inventory(image, case, side == "product")
        (target / "inventory.json").write_text(json.dumps(files, indent=2, sort_keys=True))
        if files[STATE] == initial[STATE]:
            raise ValueError("the visible state was not updated")
        timestamps = dates(image)
        (target / "dates.json").write_text(json.dumps(timestamps, sort_keys=True, indent=2))
        if side == "product":
            reference = files
            original = timestamps
        else:
            check_dates(original, timestamps, case, dates(seed))
        if files != reference:
            changed = sorted(k for k in files.keys() | reference.keys() if files.get(k) != reference.get(k))
            raise ValueError(f"different files in {case}: {changed}")
    print(f"{case} passed, 33 stops, {len(files)} files, {len(baseline)} inherited findings", flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--product", type=Path, required=True)
    p.add_argument("--build", type=Path, default=HERE / "target/device_control")
    p.add_argument("--cases", choices=CASES, nargs="+", default=CASES)
    args = p.parse_args()
    identity = receipts.environment(argparse.Namespace(emulator_identity=IDENTITY, gdb=GDB))["emulator"]
    for case in args.cases:
        run(case, args, identity)


if __name__ == "__main__":
    main()
