"""Pin direct access to the settings bytes outside the safe store.

This is a source inventory, not a safety proof. It cannot follow arbitrary
aliases, macro expansions, callbacks or indirect calls. Review those paths
when moving their owners. Count normalized spellings, including duplicates.
"""

from collections import Counter
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
PINS = Path(__file__).with_name("access.tsv")
SOURCES = ("src", "lib", "rust/crates", "freeink-sdk/libs")
COMMENTS = re.compile(r'//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"', re.S)
NATIVE = re.compile(r"\b(?:SETTINGS\b|CrossPointSettings\s*::\s*getInstance\s*\(\s*\))"
                    r"(?:\s*\.\s*\w+)?(?:\s*(?:\+\+|--|[+&|^-]?=(?!=)))?")
ROOTS = re.compile(r"\b(?:xp_settings_record|xp_servers_folder|xp_servers_format|xp_reader_folder|hub_prompt)\b")
RAW = re.compile(r"(?<!\.)\b(?:record|cfg)\s*\(\s*\)|\btable\s*::\s*record\b|\blive_settings\s*::\s*\w+")
FIELD = re.compile(r"\b(?:r|record(?:\s*\(\s*\))?)\s*\.\s*(?:get|set|put_text|field|text)"
                   r"\s*\(\s*\*?(?:[\w.]+\s*::\s*)*[\w.]+")
RADIO = re.compile(r"\.\s*(?:peer_addr|peer_name|enabled|pick|remote_count|remotes|bindings|"
                   r"prev_key_usage|next_key_usage|config)\b")
REQUEST = re.compile(r"\b(?:s|self|\(\s*\*\s*settings\s*\))\s*\.\s*(?:points|family|ui_family)\b")


def rules(path, source, members):
    yield ROOTS
    if path.suffix != ".rs":
        yield NATIVE
        if path.stem == "CrossPointSettings":
            yield members
        return
    yield RAW
    if re.search(r"(?<!\.)\brecord\s*\(\s*\)|\brecord\s*:\s*Record\b", source):
        yield FIELD
    if re.search(r"\bcfg\s*\(\s*\)", source) or path.name == "ble.rs":
        yield RADIO
    if path.name == "font_catalog.rs":
        yield REQUEST


def accesses(path, text, members):
    source = COMMENTS.sub(" ", text)
    for pattern in rules(path, source, members):
        for match in pattern.finditer(source):
            yield re.sub(r"\s+", "", match.group())


def inventory():
    layout = (ROOT / "rust/crates/xp-ffi/include/xp_settings_table.h").read_text()
    fields = re.findall(r"\bX\((\w+),\s*\d+,", layout)
    assert "keyboardLayouts" in fields and "ble" in fields
    members = re.compile(r"\b(?:" + "|".join(fields) + r")\b")
    found = Counter()
    for folder in SOURCES:
        for path in (ROOT / folder).rglob("*"):
            if "tests" in path.parts or path.name == "tests.rs":
                continue
            if path.suffix not in {".rs", ".cpp", ".c", ".cc", ".h", ".hpp", ".inl", ".inc"}:
                continue
            name = path.relative_to(ROOT).as_posix()
            for access in accesses(path, path.read_text(), members):
                found[name, access] += 1
    return found


def main():
    actual = inventory()
    expected = Counter()
    for row in PINS.read_text().splitlines():
        name, access, count = row.split("\t")
        expected[name, access] += int(count)
    if actual - expected:
        for (name, access), count in sorted((actual - expected).items()):
            print(f"{name} gained {count} × {access}", file=sys.stderr)
        return 1
    if sys.argv[1:] == ["--shrink"]:
        PINS.write_text("".join(f"{p}\t{k}\t{n}\n" for (p, k), n in sorted(actual.items())))
    elif expected != actual:
        sys.exit("Remove retired access pins with access.py --shrink")
    print(f"{sum(actual.values())} settings accesses in {len({p for p, _ in actual})} files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
