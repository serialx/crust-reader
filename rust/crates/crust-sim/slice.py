"""Record stock X3 receipts plus busy-pin samples and both sparse card images."""
import argparse
from functools import partial
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "test/ui_screens"), str(ROOT / "scripts")]
import core_set
import receipts
import stored_card
import shot_clock

instrument = receipts.instrument


def busy_return(disassembly):
    """Find the return of the display bus GPIO read, after narrowing a0 to a byte."""
    matches = []
    for body in disassembly.split("\n\n"):
        label = body.partition("\n")[0]
        if "::busTable(" not in label or not label.endswith("::_FUN(void*)>:") or "<__digitalRead>" not in body:
            continue
        returns = re.findall(r"^([a-f0-9]+):\s+[a-f0-9]+\s+ret$", body, re.M)
        if len(returns) != 1 or not re.search(r"<__digitalRead>.*zext\.b\s+a0,a0.*\bret\b", body, re.S):
            raise ValueError(f"unexpected GPIO read in {label}")
        matches.extend(returns)
    if len(matches) != 1:
        raise ValueError(f"expected one bus busy return, found {len(matches)}")
    return int(matches[0], 16)


def observe(identity, plugin, cards):
    """Run inside each receipt worker. Leave its inventory and cleanup intact."""
    instrument(identity)
    core_set.hook(plugin)
    seed, record = stored_card.seed, stored_card.record

    def before(cli, image, puts):
        files = seed(cli, image, puts)
        dest = cards / image.parent.name
        dest.mkdir(parents=True)
        subprocess.run(["cp", "-c", image, dest / "input.img"], check=True)
        return files

    def after(case):
        files = record(case)
        subprocess.run(["cp", "-c", case / "run/card.img", cards / case.name / "card.img"], check=True)
        return files

    stored_card.seed, stored_card.record = before, after


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("build", "out", "emulator-identity", "gdb"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--jobs", type=int, choices=(1, 2), default=1)
    parser.add_argument("--slots", type=int, choices=range(1, receipts.POOL + 1), nargs="+", required=True)
    parser.add_argument("--cases", nargs="+", required=True)
    parser.add_argument("--screenshot-clock", action="store_true", help="record a single Power + Down chord per case")
    args = parser.parse_args()
    assembly = subprocess.check_output(["riscv32-esp-elf-objdump", "-dC", args.build / "firmware.elf"], text=True)
    pc = busy_return(assembly)
    defines, tags = shot_clock.resolve(args.build / "firmware.elf", assembly) if args.screenshot_clock else ("", {})
    print(f"bus busy return {pc:#x}", flush=True)
    root = args.out.resolve()
    root.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as tmp:
        # A shared receipt hit would lack the input image and the busy samples.
        args.side, args.store, args.max_mib = "parent", Path(tmp) / "store", 0
        args.out, args.port = root / "slice-p", receipts.opds_download.DEFAULT_PORT
        core_set.PLUGIN = Path(tmp) / "edges.c"
        core_set.PLUGIN.write_text(defines + f"#define BUSY_RETURN {pc:#x}\n" + Path(__file__).with_name("edges.c").read_text())
        plugin = core_set.build_plugin(receipts.read(args.emulator_identity), Path(tmp) / "edges.so")
        receipts.instrument = partial(observe, plugin=plugin, cards=root / "cards")
        receipts.run(args)
    for name in args.cases:
        samples = (args.out / name / name / "run.coverage").read_bytes()
        if not samples or set(samples.split()) - {b"0", b"1"}:
            raise ValueError(f"{name}: missing or invalid busy samples")
        (root / f"{name}.busy").write_bytes(samples)
        if tags:
            shot_clock.save(args.out / name / name, tags, root / f"{name}.clock")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, RuntimeError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
