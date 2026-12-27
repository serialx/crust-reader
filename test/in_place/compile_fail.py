"""Run with python3 test/in_place/compile_fail.py. Only complete owners are executed."""
from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
SHELL = HERE.parents[1] / "rust/crates/xp-ffi/src/app/catalog/shell.rs"


def declaration(source, name):
    body = source.split(f"struct {name}", 1)[1].split("{", 1)[1].split("\n}", 1)[0]
    return re.findall(r"^    (\w+):", body, re.MULTILINE)


def transcript(binary, names):
    lines = subprocess.check_output([binary], text=True).splitlines()
    drops = Counter(line.removeprefix("drop ") for line in lines if line.startswith("drop "))
    if drops != Counter(names):
        raise AssertionError(f"expected one drop per field, got {drops}")
    expected = ["request", "refused", "request"]
    expected.extend(f"write {name}" for name in names)
    expected.append("ready")
    expected.extend(f"drop {name}" for name in names)
    expected.append("done")
    if lines != expected:
        raise AssertionError(f"expected {expected}, got {lines}")
    print(binary.name, " / ".join(lines))


def reject(source, directory, label, old, new, code):
    if source.count(old) != 1:
        raise AssertionError(f"{label} mutation did not match one field")
    path = directory / f"{label}.rs"
    path.write_text(source.replace(old, new))
    result = subprocess.run(
        ["rustc", "--edition=2021", "--crate-type=lib", "--emit=metadata",
         "--error-format=json", "--out-dir", directory, path],
        capture_output=True, text=True,
    )
    diagnostics = [json.loads(line) for line in result.stderr.splitlines()]
    # Some rustc versions omit E0027 for an exhaustive pattern in a macro.
    errors = [d for d in diagnostics if d["level"] == "error" and d["spans"]]
    reasons = [(d.get("code") or {}).get("code") or d["message"] for d in errors]
    allowed = [code]
    if code == "E0027":
        allowed.append("pattern requires `..` due to inaccessible fields")
    if result.returncode != 1 or len(reasons) != 1 or reasons[0] not in allowed:
        raise AssertionError(f"{label}: expected {code}, got {result.returncode}: {result.stderr}")
    print(label, reasons[0])


def main():
    path = HERE / "fields.rs"
    source = path.read_text()
    production = SHELL.read_text()
    names = declaration(production, "Shell")
    control = declaration(production, "Control")
    if len(names) != 13 or names != declaration(source, "Shell"):
        raise AssertionError("update the host copy to match the catalog Shell declaration")
    if len(control) != 6 or control != declaration(source, "Control"):
        raise AssertionError("update the host copy to match the catalog Control declaration")
    # The nested owner drops its six counted values at the position of control.
    at = names.index("control")
    names[at:at + 1] = control
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        line = "        result: Cell::new(None),"
        reject(source, directory, "missing", line, "", "E0027")
        reject(source, directory, "duplicate", line, line + "\n" + line, "E0025")
        reject(source, directory, "wrong_type", line, "        result: false,", "E0308")
        reject(source, directory, "wrong_delegate", "frame => init_frame,",
               "frame => init_visit,", "E0308")
        nested = "                model: input.model,"
        reject(source, directory, "missing_nested", nested, "", "E0027")
        reject(source, directory, "duplicate_nested", nested, nested + "\n" + nested, "E0025")
        for name, flags in [("manual", ["--cfg", "manual"]), ("checked", [])]:
            binary = directory / name
            subprocess.run(["rustc", "--edition=2021", "--cfg", "trace", *flags,
                            path, "-o", binary], check=True)
            transcript(binary, names)


if __name__ == "__main__":
    main()
