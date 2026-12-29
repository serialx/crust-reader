"""Check X3 Files and broken-book cases against independent chip recordings."""
import argparse
import hashlib
from pathlib import Path
import struct
import tempfile

import ledger
import settings_run
from ledger import recording

STOCK = [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in ("empty-files", "files-sort")]
CASES = STOCK + [f"x3-o0-d{dark}-{group}" for dark in (0, 1) for group in (
    "files-folder", "files-delete", "files", "files-t0", "files-t2", "files-t3",
)]
BROKEN = [f"x3-o0-d{dark}-broken-book{suffix}" for dark in (0, 1)
          for suffix in ("", "-t0", "-t2", "-t3", "-t4")]
RENAME = [f"x3-o0-d{dark}-files-t{theme}" for dark in (0, 1) for theme in range(4)]
CANCEL = [f"x3-o0-d{dark}-file-cancel" for dark in (0, 1)]


def rename_contracts(names):
    # lane_kit/rename.py samples the heap before the mark after each shot.
    suite = recording.core_set.suite()
    for name, selection in recording.receipts.selections(names):
        contract = recording.contracts.expected_contract(suite, *selection)
        steps = []
        for step in contract["steps"]:
            steps.append(step)
            if step.startswith("shot:"):
                steps.append("heap:" + step[5:])
        contract["steps"] = steps
        yield name, contract


def cancel_contracts(names):
    # lane_kit/launch.py:spec adds one Back and uses the ordinary short start.
    suite = recording.core_set.suite()
    files = next(g for g in suite["groups"] if g["id"] == "files")
    screen = dict(id="return", activity="FileBrowser", steps=["press:back"])
    group = dict(files, id="file-cancel", screens=files["screens"] + [screen])
    for name in names:
        contract = recording.contracts.expected_contract(suite, group, "x3", 0, CANCEL.index(name))
        contract["steps"] = list(recording.receipts.marked_steps(group, "x3"))
        # The launch script puts assets on the card before the two configs.
        contract["staged"].sort(key=lambda f: f["source"].startswith("config/"))
        yield name, contract


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def free_clusters(path):
    """Count unallocated entries in the first FAT of the one-partition FAT32 fixture."""
    with path.open("rb") as image:
        image.seek(454)
        start = 512 * int.from_bytes(image.read(4), "little")
        image.seek(start)
        boot = image.read(512)
        size, per_cluster, reserved, copies = struct.unpack_from("<HBHB", boot, 11)
        total, sectors = struct.unpack_from("<II", boot, 32)
        if size != 512 or not per_cluster or not copies or not sectors:
            raise ValueError(f"invalid FAT32 fixture {path}")
        count = (total - reserved - copies * sectors) // per_cluster
        if count <= 0 or count + 2 > sectors * size // 4:
            raise ValueError(f"invalid cluster count in {path}")
        image.seek(start + reserved * size + 8)
        fat = image.read(count * 4)
        if len(fat) != count * 4:
            raise ValueError(f"short FAT in {path}")
        return sum((entry & 0x0fffffff) == 0 for entry, in struct.iter_unpack("<I", fat))


def check(args, name, parts):
    final = args.cards / name / "card.img"
    ledger.verify_card(final, parts["card"])
    expected = digest(final)
    free = free_clusters(final)
    panel = parts["panel"]
    first = None
    for run in range(1, args.runs + 1):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            # This compares all CS intervals and request kinds in order, each marked
            # shot against its source replay, and every sector (including attributes).
            settings_run.check(args, name, parts, root)
            image = root / "work.img"
            if free_clusters(image) != free or digest(image) != expected:
                raise ValueError(f"{name}: free space or final card digest changed")
            # Also compare the native event stream and every observed replay between runs.
            actual = {p.name: digest(p) for p in root.glob("events*")}
            if first is not None and first != actual:
                raise ValueError(f"{name}: different panel events or replays on repeat")
            first = actual
        print(name, run, len(parts["shots"]), len(panel["cs"]), panel["refreshes"],
              ",".join(panel["requests"]), len(parts["card"]), free, expected, sep="\t", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("tools", "build", "recordings"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--heap", type=int, required=True, help="measured chip DRAM budget in bytes")
    parser.add_argument("--runs", type=int, choices=(1, 2), default=2)
    parser.add_argument("--lane", choices=("stock", "launch", "rename"), default="stock")
    parser.add_argument("cases", nargs="*")
    args = parser.parse_args()
    defaults, allowed, definitions = {
        "stock": (STOCK, CASES + BROKEN, recording.definitions),
        "rename": (RENAME, RENAME, rename_contracts),
        "launch": (CANCEL, CANCEL, cancel_contracts),
    }[args.lane]
    names = args.cases or defaults
    if not set(names) <= set(allowed):
        parser.error(f"unexpected X3 case for {args.lane}")
    args.batch = args.recordings / "slice-p"
    args.cards = args.recordings / "cards"
    args.samples = args.recordings
    args.replay = True
    for name, parts in ledger.records(args.batch, args.build, names, definitions):
        check(args, name, parts)


if __name__ == "__main__":
    main()
