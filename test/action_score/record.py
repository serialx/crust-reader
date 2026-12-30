"""Prepare pinned X3 inputs and capture fresh runs with the macOS observer."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys

from compare import WINDOWS, check, digest, schedule

HERE = WINDOWS.parent
sys.path.append(str(HERE.parent / "ui_screens"))
import fixtures
import receipts
import stored_card


def save(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n")


def observer(root, qemu):
    flags = subprocess.check_output(["pkg-config", "--cflags", "glib-2.0"], text=True).split()
    subprocess.run(["cc", "-dynamiclib", "-undefined", "dynamic_lookup", "-O2",
                    "-I", qemu.parents[1] / "include", *flags, HERE / "observer.c", "-o", root / "spy.so"],
                   check=True)
    nm = subprocess.check_output(["nm", qemu], text=True)
    symbols = {parts[2]: parts[0] for line in nm.splitlines() if len(parts := line.split()) == 3}
    return ",".join(f"{key}={symbols['_' + key]}" for key in
                    ("qemu_get_cpu", "icount_get_progress_ns", "icount_get_raw", "icount_add_stall"))


def ranges(elf, names):
    # ESP32-C3 ROM ets_delay_us, fixed for the pinned ROM.
    found = {names[0]: "400462cc 1c"}
    nm = subprocess.check_output(["riscv32-esp-elf-nm", "-SC", "--defined-only", elf], text=True)
    for line in nm.splitlines():
        fields = line.split(None, 3)
        if len(fields) == 4 and fields[3] in names:
            check(fields[3] not in found, "ambiguous symbol " + fields[3])
            found[fields[3]] = " ".join(fields[:2])
    for name in names[:15]:
        check(name in found or "X3BandTransfer" in name or "busyIdle" in name, "missing " + name)
    return "".join(found.get(name, "0 0") + "\n" for name in names)


def seed(root, name, case, config, cli):
    folder = root / name
    folder.mkdir()
    settings = config["settings"].copy()
    if "sleepScreen" in case:
        settings["sleepScreen"] = case["sleepScreen"]
    save(folder / "settings.json", settings)
    save(folder / "state.json", config["boot_state"])
    puts = [(folder / f, "/.crosspoint") for f in ("settings.json", "state.json")]
    if name == "sleep":
        asset = folder / case["fixture"]
        fixtures.overlay_png(asset, "rgba", 528, 792)
    elif name in ("jpeg", "xtc", "native"):
        kind = {"jpeg": "image-jpeg", "xtc": "xtc-gray", "native": "xtc-gray-full"}[name]
        [(asset, _)] = fixtures.prepare(folder, kind)
    else:
        asset = HERE.parent / "epubs" / case["fixture"]
    check(digest(asset) == case["sha256"], "wrong fixture " + name)
    card = folder / (name + ".img")
    stored_card.seed(cli, card, puts + [(asset, "/")])
    with card.open("rb") as src, gzip.open(folder / "sd.gz", "wb", compresslevel=1) as dest:
        shutil.copyfileobj(src, dest, 1024 * 1024)
        src.seek(0)
        case["sd_sha256"] = hashlib.file_digest(src, "sha256").hexdigest()
    case["sd_gz_sha256"] = digest(folder / "sd.gz")
    save(folder / "meta.json", dict(card=case["sd_sha256"], file_sha=case["sha256"],
                                     steps=case["steps"], penalty_ns=config["cache"]["penalty_ns"]))


def verify_emulator(identity, config):
    check(digest(identity) == config["emulator"], "wrong emulator identity")
    emu = json.loads(identity.read_text())
    for key in ("cli", "qemu", "rom"):
        check(digest(Path(emu[key])) == emu[key + "_sha256"], "wrong " + key)
    return emu


def prepare(args):
    root = args.root
    config = json.loads(WINDOWS.read_text())
    config.update(json.loads(args.pins.read_text()))
    config.pop("prefix", None)
    emu = verify_emulator(args.identity, config)
    root.mkdir()
    shutil.copyfile(args.identity, root / "emulator-identity.json")
    config["plugin"] = observer(root, Path(emu["qemu"]))
    config["images"] = {side: config["images"][side] for side in args.sides}
    for side, image in config["images"].items():
        folder = args.images / image["folder"]
        app = folder / "firmware.bin"
        check(digest(app) == image["bin"] and app.stat().st_size == image["size"], "wrong BIN " + side)
        flash = root / (side + ".bin")
        subprocess.run([emu["cli"], "flash", app, flash, "--machine", "x3"], check=True)
        image["flash"] = digest(flash)
        limits = ""
        if image["elf"]:
            elf = folder / "firmware.elf"
            check(digest(elf) == image["elf"], "wrong ELF " + side)
            limits = ranges(elf, config["waits"])
        (root / (side + ".ranges")).write_text(limits)
    for name, case in config["cases"].items():
        seed(root, name, case, config, emu["cli"])
    save(root / "pins.json", config)


def capture(root, config, emu, name, side, repeat):
    folder = root / name
    path = folder / f"{side}-{repeat}"
    path.mkdir()
    steps = schedule(config["cases"][name], repeat)["steps"]
    plugin = (f"{root}/spy.so,{config['plugin']},ranges={root}/{side}.ranges,"
              f"out={path}/spy.txt,pen={config['cache']['penalty_ns']}")
    # The CLI locks even a read-only seed. Give each process its own APFS clone.
    clone = path / (name + ".img")
    subprocess.run(["cp", "-c", folder / clone.name, clone], check=True)
    cmd = [emu["cli"], "run", root / (side + ".bin"), "--machine", "x3", "--qemu",
           Path(emu["qemu"]).parent, "--sleep", "off", "--timeout", "120", "--out", path / "run",
           "--sd", clone, "--qemu-arg=-plugin", "--qemu-arg=" + plugin, *steps]
    with receipts.slot(range(1, 13)) as slot, (path / "stdout.jsonl").open("w") as output:
        print(name, side, repeat, "slot", slot, flush=True)
        with (path / "stderr.log").open("w") as error:
            subprocess.run(cmd, stdout=output, stderr=error, check=True)
    clone.unlink()
    original = (folder / "settings.json").read_bytes()
    data, = [data for file, data, _ in stored_card.files35(path) if file == "/.crosspoint/settings.json"]
    before, after = json.loads(original), json.loads(data)
    save(path / "settings-diff.json", dict(rewritten=original != data, added=sorted(after.keys() - before.keys()),
                                           changed=[k for k in before if before[k] != after.get(k)],
                                           removed=sorted(before.keys() - after.keys())))
    (path / "run/card.img").unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("sides", nargs="+")
    parser.add_argument("--pins", type=Path, default=HERE / "release.json")
    parser.add_argument("--identity", type=Path, default=Path("/tmp/crust/emu/emulator-identity.json"))
    parser.add_argument("--images", type=Path, default=Path("/tmp/crust/keep"))
    parser.add_argument("--jobs", type=int, choices=range(1, 5), default=4)
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--cases", nargs="+")
    parser.add_argument("--repeats", nargs="+", type=int, default=range(1, 8))
    args = parser.parse_args()
    root = args.root = args.root.resolve()
    if args.prepare:
        prepare(args)
        return
    config = json.loads((root / "pins.json").read_text())
    emu = verify_emulator(root / "emulator-identity.json", config)
    cases = args.cases or config["cases"]
    for name in cases:
        with (root / name / (name + ".img")).open("rb") as card:
            check(hashlib.file_digest(card, "sha256").hexdigest() == config["cases"][name]["sd_sha256"],
                  "wrong seed " + name)
    for side in args.sides:
        check(digest(root / (side + ".bin")) == config["images"][side]["flash"], "wrong flash")
    with ThreadPoolExecutor(args.jobs) as pool:
        tasks = [pool.submit(capture, root, config, emu, name, side, repeat)
                 for repeat in args.repeats for name in cases
                 if repeat <= 2 or name in ("epub", "keyboard", "library") for side in args.sides]
        for task in tasks:
            task.result()


if __name__ == "__main__":
    main()
