"""Read a stock X3 capture without updating the historical recording index."""
import argparse
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "test/reference"))
import importlib.util
import recording
import guard_pair
import stored_card
from capture import sha
from receipts import read

spec = importlib.util.spec_from_file_location("index57", ROOT / "test/reference/reference.py")
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)


def first_difference(label, expected, actual):
    for pos, (left, right) in enumerate(zip(expected, actual), 1):
        if left != right:
            raise ValueError(f"{label} {pos}: expected {left!r}, got {right!r}")
    if len(expected) != len(actual):
        raise ValueError(f"{label} {min(len(expected), len(actual)) + 1}: "
                         f"expected {len(expected)} entries, got {len(actual)}")


def capture(root, summary, row, contract, traced):
    name = row["case"]
    recording.check_inventory(root, row)
    parts = recording.collect(root, summary, row, contract, False)
    if parts["manifest"]["artifacts"]["firmware.bin"] != traced:
        raise ValueError(f"{name}: wrong traced image")
    recording.check_wire(parts["panel"], read(root / "receipt.json"))
    return parts


def records(batch, build, names, definitions=recording.definitions):
    summary = read(batch / "receipts.json")
    recording.check_source(summary, False)
    for file, digest in summary["artifacts"].items():
        if sha(build / file) != digest:
            raise ValueError(f"wrong build for {file}")
    rows = {row["case"]: row for row in summary["cases"]}
    if len(rows) != len(summary["cases"]) or not names or len(set(names)) != len(names):
        raise ValueError("expected distinct cases")
    with guard_pair.trace_build(build) as image:
        traced = sha(image / "firmware.bin")
    for name, contract in definitions(names):
        if name not in rows:
            raise ValueError(f"missing recording for {name}")
        yield name, capture(batch / name, summary, rows[name], contract, traced)


def verify_card(image, expected):
    actual = stored_card.inventory(stored_card.image_files(image))
    if actual != expected:
        raise ValueError(f"{image}: differing card files {sorted(actual.items() ^ expected.items())}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", type=Path, required=True)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--cards", type=Path)
    parser.add_argument("names", nargs="+")
    args = parser.parse_args()
    index = read(reference.INDEX)
    store = reference.Store(reference.STORE)
    for name, parts in records(args.batch, args.build, args.names):
        if args.cards:
            case = args.cards / name
            verify_card(case / "input.img", {path: key for path, (key, _) in parts["seed"].items()})
            verify_card(case / "card.img", parts["card"])
        old = reference.load(index, name, store)
        for part in ("steps", "inputs", "seed"):
            if old[part] != parts[part]:
                raise ValueError(f"{name}: {part} changed since step 57")
        panel = parts["panel"]
        try:
            for key in ("cs", "requests"):
                first_difference(key, old["panel"][key], panel[key])
            history = "equal"
        except ValueError as difference:
            history = str(difference)
        print(name, len(panel["cs"]), panel["refreshes"], history, sep="\t")


if __name__ == "__main__":
    main()
