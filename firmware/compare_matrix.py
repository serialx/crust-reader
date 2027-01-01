#!/usr/bin/env python3
"""Compare an esp-hal UI oracle with the step 81 recordings, one process per case."""

import argparse
import csv
import json
import re
import subprocess
import sys
import traceback
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from pathlib import Path

import card_check
import cases

sys.path.insert(0, str(cases.SCREENS))
import guard_pair
import receipts

STORE = cases.STORE
LIST = STORE.parents[1] / "all.txt"
PRODUCT = STORE.parents[2] / "base-join81/device_control"
FIELDS = "case pictures changes files calls product refreshes empty panel fsck read error".split()
EMPTY = "- 0 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"


def clean(rows):
    payload = []
    # The reference can issue two empty selects before the first command.
    for row in rows:
        if row != EMPTY or payload[-1:] != ["RESET"]:
            payload.append(row)
    return payload


def panel(before, after, board):
    command = cases.refresh_command(board)
    old, _, a = guard_pair.wire(before, command)
    new, _, b = guard_pair.wire(after, command)
    ref, now = clean(old), clean(new)
    return dict(product=a, refreshes=b, empty=(len(old) - len(ref)) - (len(new) - len(now)), panel=ref == now)


def persistence_errors(log):
    tag = "[ERR] [PERSIST]"
    return [line.partition(tag)[2].strip() for line in log.splitlines() if tag in line]


def expected_readback(run, name):
    if not name.endswith("-opds-legacy"):
        return []

    # This fixture blocks the format migration by putting a nonempty
    # directory at the temporary file path. The product retries on boot.
    source = "/.crosspoint/opds.json"
    reference = cases.reference(name)
    recorded = (reference / "run/log.txt").read_text(errors="replace")
    boot = persistence_errors(recorded.partition("Entering activity: Boot")[0])
    if boot != [f"Failed to write {source}", f"Failed to resave {source} after format update"]:
        raise ValueError("unexpected recorded OPDS migration")
    if persistence_errors((run / "log.txt").read_text(errors="replace")) != persistence_errors(recorded):
        raise ValueError("OPDS migration differs from the recording")
    for folder in (reference, run.parent):
        entries = json.loads((folder.parent / "manifest.json").read_bytes())["runs"]
        entry, = (row for row in entries if row["name"] == name)
        for path in (source, source + ".tmp/keep.txt"):
            if entry["seed"][path] != entry["card_files"][path]:
                raise ValueError("blocked OPDS migration changed the card")
    return boot


def check_card(run, cli, name, product):
    image = run / "card.img"
    status = card_check.check(image)
    text = status.stdout + status.stderr
    (run / "fsck.txt").write_text(text)
    if status.returncode or re.search(r"^Warning: (?!\d+ files, \d+ KiB free)", text, re.M):
        raise ValueError("card check failed")
    if product:
        # The reference opens a clone. Never let a second firmware change
        # the first one's output before the comparisons have completed.
        script = run / "read-back.txt"
        script.write_text("wait-log:Entering activity: ([^B]|B[^o]|Bo[^o]|Boo[^t])\nwait-quiet:1\n")
        dest = run / "read-back"
        subprocess.run(
            [
                cli["cli"],
                "run",
                product,
                "--machine",
                name[:2],
                "--qemu",
                Path(cli["qemu"]).parent,
                "--sleep",
                "off",
                "--rtc",
                "2026-01-01T09:00:00",
                "--timeout",
                "40",
                "--out",
                dest,
                "--script",
                script,
                "--sd",
                image,
            ],
            check=True,
            timeout=90,
        )
        log = (dest / "log.txt").read_text(errors="replace")
        if persistence_errors(log) != expected_readback(run, name):
            raise ValueError("product persistence errors differ on readback")
        if not re.search(r"Entering activity: (?!Boot)\w+", log):
            raise ValueError("product could not reopen card")


def lists(args, name, out, cli):
    import matrix_replay
    import sd_list_replay

    # Each sd-list name owns one or four independent card and panel runs.
    # The enclosing worker already has an emulator slot.
    root = out / "capture"
    ref = STORE / out.name
    options = argparse.Namespace(
        emulator_identity=args.emulator_identity,
        machine="x3",
        sleep_menu=name.endswith("-menu"),
        slots=(),
        build=args.build,
        out=root,
    )
    guard_pair.trace_build = nullcontext
    receipts.slot = lambda slots: nullcontext()
    with matrix_replay.observe(cli, root, "Home"):
        sd_list_replay.run(options)
    expected = {p.name for p in ref.iterdir() if p.is_dir()}
    if not expected or expected != {p.name for p in root.iterdir() if p.is_dir()}:
        raise ValueError("incomplete sd-list group")
    result = dict(
        case=name,
        pictures=0,
        changes=0,
        files=True,
        calls=True,
        product=0,
        refreshes=0,
        empty=0,
        panel=True,
        fsck=True,
        read=bool(args.product),
    )
    for key in sorted(expected):
        old, here = ref / key, root / key
        a, b = cases.photos(old), cases.photos(here)
        result["pictures"] += len(a)
        result["changes"] += sum(a.get(k) != b.get(k) for k in a.keys() | b.keys())
        # The store retained the exported BMP, named by uptime.
        (left,) = old.glob("*.bmp")
        (right,) = here.glob("*.bmp")
        result["files"] &= left.read_bytes() == right.read_bytes()
        wire = panel(old / "wire", here / "wire", key)
        result["panel"] &= wire["panel"]
        for field in ("product", "refreshes", "empty"):
            result[field] += wire[field]
        check_card(here / "run", cli, key, args.product)
    (out / "row.json").write_text(json.dumps(result))


def single(args, name, out):
    import fault
    import matrix_fixtures

    if name.startswith("clock/") or name.endswith("-sl3-exit"):
        args.build = args.fixtures
    cli = receipts.environment(args)["emulator"]
    import matrix_kit

    if not name.startswith(matrix_kit.PREFIXES) or (STORE / out.name / "all-files.json").exists():
        matrix_fixtures.scan(fault, args.out / "symbols")
    import matrix_replay

    with matrix_replay.reserve(args, name):
        if name.startswith("sd-list/"):
            return lists(args, name, out, cli)
        if "/" not in name:
            ref = cases.reference(name)
            cases.capture_one(out / "capture", name, args.build, args.gdb)
            here = out / "capture" / name
            r = cases.compare(ref, here)
            r.update(panel(ref / "wire", here / "wire", name))
            result = dict(
                case=name,
                pictures=r["pictures"],
                changes=len(r["changed_shots"]),
                files=not r["changed_files"] and r["screenshots_match"],
                calls=True,
                **{k: r[k] for k in ("product", "refreshes", "empty", "panel")},
            )
            (out / "comparison.json").write_text(json.dumps(r, indent=2))
        else:
            old, here = matrix_replay.capture(args, name, out, cli)
            before, after = cases.photos(old), cases.photos(here)
            changed = sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))
            files, calls = matrix_replay.inventory(name, STORE / out.name, old, here)
            wire = old / "wire.txt" if (old / "wire.txt").exists() else old / "wire"
            current = here / "wire.txt" if (here / "wire.txt").exists() else here / "wire"
            report = panel(wire, current, name.split("/")[-1])
            (out / "comparison.json").write_text(json.dumps(dict(changed_shots=changed, changed_files=files)))
            result = dict(
                case=name, pictures=len(before), changes=len(changed), files=not files, calls=calls, **report
            )
        (out / "row.json").write_text(json.dumps(result))
        check_card(here / "run", cli, name.split("/")[-1], args.product)
        result.update(fsck=True, read=bool(args.product))
        (out / "row.json").write_text(json.dumps(result))


def passed(row):
    return (
        not row.get("error")
        and not row["changes"]
        and row["files"]
        and row["calls"]
        and row["refreshes"] == row["product"]
        and row["panel"]
        and row["fsck"]
    )


def run(args, name):
    out = args.out / name.replace("/", "+")
    out.mkdir()
    with (out / "capture.log").open("wb") as log:
        proc = subprocess.run(
            [sys.executable, "-B", __file__, "--worker", *sys.argv[1:], "--one", name],
            stdout=log,
            stderr=log,
            cwd=cases.ROOT,
        )
    data = out / "row.json"
    row = json.loads(data.read_bytes()) if data.exists() else dict(case=name)
    if proc.returncode:
        why = out / "error"
        row["error"] = why.read_text() if why.exists() else f"exit-{proc.returncode}"
    print(name, "pass" if passed(row) else row, flush=True)
    for disk in out.rglob("*.img"):
        if disk.is_file() and not disk.is_symlink():
            disk.unlink()
    return row


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--build", type=Path, default=cases.BUILD)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--list", type=Path)
    p.add_argument("--product", type=Path)
    p.add_argument("--fixtures", type=Path, help="output of fixture_build.py for clock/ and sl3-exit")
    p.add_argument("--gdb", type=Path, default=cases.GDB)
    p.add_argument("--emulator-identity", type=Path, default=cases.IDENTITY)
    p.add_argument("--slots", type=int, choices=range(1, 13), default=4)
    p.add_argument("--jobs", type=int, choices=range(1, 5), default=2)
    p.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    p.add_argument("--one", help=argparse.SUPPRESS)
    p.add_argument("names", nargs="*")
    args = p.parse_args()
    args.out = args.out.resolve()
    args.build = args.build.resolve()
    if args.fixtures:
        args.fixtures = args.fixtures.resolve()
    if args.product:
        args.product = args.product.resolve()
    if args.worker:
        out = args.out / args.one.replace("/", "+")
        try:
            single(args, args.one, out)
        except Exception as e:
            frame = traceback.extract_tb(e.__traceback__)[-1]
            (out / "error").write_text(f"{type(e).__name__}-{Path(frame.filename).stem}{frame.lineno}")
            raise
        return 0
    names = args.names + (args.list.read_text().splitlines() if args.list else [])
    if not names or len(names) != len(set(names)) or not set(names) <= set(LIST.read_text().splitlines()):
        p.error("supply unique names from all.txt")
    if any(n.startswith("clock/") or n.endswith("-sl3-exit") for n in names) and not args.fixtures:
        p.error("clock and sl3-exit need --fixtures")
    if args.jobs > args.slots:
        p.error("more jobs than available emulator slots")
    if args.out.exists():
        p.error("use a new output folder")
    args.out.mkdir(parents=True)
    receipts.environment(args)
    import matrix_fixtures

    matrix_fixtures.symbol_image(args.build, args.out / "symbols")
    import matrix_kit

    if any(n.startswith("exercise/x3-picture-") for n in names):
        matrix_fixtures.displayed_source(args.gdb, args.build, args.out / "symbols")
    if any(n.startswith(matrix_kit.PREFIXES) for n in names):
        matrix_kit.prepare(args)
    with (args.out / "cases.tsv").open("w") as f, ThreadPoolExecutor(args.jobs) as pool:
        writer = csv.DictWriter(f, fieldnames=FIELDS, delimiter="\t", lineterminator="\n")
        writer.writeheader()
        n = 0
        for row in pool.map(lambda name: run(args, name), names):
            writer.writerow(row)
            f.flush()
            n += passed(row)
        print(f"{n} of {len(names)} passed")
    return int(n != len(names))


if __name__ == "__main__":
    sys.exit(main())
