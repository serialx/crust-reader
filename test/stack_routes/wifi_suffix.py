"""Check the linked Wi-Fi font-open suffix against the reviewed read-only path."""

from collections import Counter
from functools import cache
import hashlib
import json
from pathlib import Path
import re

from linked import require

OPEN = "HalStorage::openFontFile(char const*, HalFile&)"
SIZE = "HalFile::fileSize()"
LFN = "FatFile::open(FatFile*, FatLfn_t*, int)"
DATED_LFN = "77c1e7128fccb4fcc79ab68a5959d013e5c1ea83f281b00ae98c4624eb503731"
CREATE = "FatFile::createLFN(unsigned short, FatLfn_t*, unsigned char)"
# These bodies carry the flags from the HAL to the sole excluded call.
FLAGS = (OPEN, "FsVolume::open(char const*, int)", "FsBaseFile::open(FsVolume*, char const*, int)",
         "FatFile::open(FatVolume*, char const*, int)", "FatFile::open(FatFile*, char const*, int)", LFN)


def check_entry(prefixes, definitions, calls):
    entries = {row["frames"][-1]["name"] for row in prefixes.values()}
    require(entries == {"xp_native_sd_file_open"}, f"Requalify Wi-Fi suffix entries: {sorted(entries)}")
    for entry in entries:
        targets = calls.get(entry, [])
        require(targets == [OPEN, SIZE], f"{entry}: expected the font open and size calls, got {targets}")
        for target in targets:
            require(definitions.get(target), f"Wi-Fi suffix missing linked entry: {entry} -> {target}")


def flag_proof(disassembly):
    """Keep local branches, registers and immediate flags, ignoring link addresses."""
    proof = {}
    for name in FLAGS:
        marker = f" <{name}>:\n"
        require(disassembly.count(marker) == 1, f"Expected one Wi-Fi flags body: {name}")
        body = disassembly.split(marker)[1].split("\n\n")[0]
        instructions = []
        for line in body.splitlines():
            op, *args = line.split()[2:]
            operands = " ".join(args)
            if op in ("lui", "auipc"):
                operands = operands.split(",")[0]
            elif " # " in operands:
                # Absolute data references and long calls are relocated by the linker.
                operands = re.sub(r"-?\d+([(]\w+[)])? # .*", r"@\1", operands)
            else:
                operands = re.sub(r"[0-9a-f]{8} <", "<", operands)
                if name == FLAGS[-2] and op == "lw" and operands.endswith("(s3)"):
                    # Second load of __stack_chk_guard has no objdump annotation.
                    operands = re.sub(r"-?\d+\(s3\)", "@(s3)", operands)
            instructions.append(f"{op} {operands}")
        # SdFatConfig.h:311 uses FS_DATE(compileYear(), 1, 1). The final
        # nine instructions load 33 and (year - 1980) * 2, store three
        # pairs and jump back to +0x268. Map only the high byte to 2026.
        # The digest still pins the branch, low byte, six stores and jump.
        if name == LFN and len(instructions) >= 9 and instructions[-9] == "li a4,33":
            high = re.fullmatch(r"li a5,([1-9][0-9]{1,2})", instructions[-8])
            if high and int(high[1]) in range(92, 255, 2):  # 2026 through 2107
                instructions[-8] = "li a5,92"
        proof[name] = hashlib.sha256("\n".join(instructions).encode()).hexdigest()
    return proof


def physical_bound(physical):
    """Same shared charges as physical.py, retaining even the dirty writeback."""
    graph = {row["name"]: row for row in physical["functions"]}
    require(CREATE in graph[LFN]["callees"], "Recheck FAT long-name creation")
    visited = set()

    @cache
    def cost(name):
        visited.add(name)
        if name in ("__assert_func", "__stack_chk_fail"):
            return physical["C_fatal"]
        row = graph[name]
        if row["shared_capsule"] is not None:
            return row["shared_capsule"]
        # FatFileLFN.cpp:378 requires O_CREAT and write mode. Keep cmpName,
        # cache sync, all other open branches, error logging and lock waits.
        children = (c for c in row["callees"] if (name, c) != (LFN, CREATE))
        return row["frame"] + max(map(cost, children), default=0)

    # HalFile::fileSize() is a sibling after successful open. Its checked
    # definition has a 16-byte frame and only the assertion and a zero-frame leaf.
    peak = max(cost(OPEN), 16 + max(cost("__assert_func"), cost("FsBaseFile::fileSize() const")))
    return peak, visited


def inventory(out, prefixes):
    work = out / "stack/candidate/default"
    physical = json.loads((out / "sleep/RESULT.json").read_bytes())
    require(physical["elf_sha256"] == prefixes["elf_sha256"], "Mixed Wi-Fi and storage images")
    suffix, names = physical_bound(physical)
    names.add(SIZE)
    names = {name for name in names if not name.startswith("ROM::") and name != "SD read-stop state capsule"}
    entries = {route["frames"][-1]["name"]: [] for route in prefixes["routes"].values()}
    members = {name: [] for name in sorted(names)}
    with (work / "resolved-calls.jsonl").open() as stream:
        for line in stream:
            row = json.loads(line)
            name = row["name"]
            if name in entries:
                entries[name].extend(call["name"] for call in row["calls"])
            if name in members:
                targets = Counter(call["name"] for call in row["calls"])
                members[name].append(dict(frame=row["frame"], targets=targets))
    require(all(members.values()), "Missing linked Wi-Fi member")
    require(members[SIZE] == [dict(frame=16, targets={"__assert_func": 1, "FsBaseFile::fileSize() const": 1})],
            "Requalify the font size call")
    proof = flag_proof((out / "sleep/disassembly.txt").read_text())
    return entries, dict(definitions=members, read_only=proof, suffix=suffix)


def check(out, prefixes, wifi, *, gh_release=False):
    entries, actual = inventory(out, prefixes)
    if gh_release:
        # Level 1 removes the GPIO diagnostics. __digitalWrite and
        # perimanGetPinBus retain just one child each, and no longer
        # reach pathToFileName or perimanGetTypeName through this suffix.
        members = wifi["definitions"].copy()
        for name in ("pathToFileName", "perimanGetTypeName"):
            del members[name]
        members["__digitalWrite"] = [dict(frame=16, targets={"perimanGetPinBus": 1})]
        members["perimanGetPinBus"] = [dict(frame=16, targets={"__lshrdi3": 1})]
        wifi = dict(wifi, definitions=members)
    # wifi.json records default with the check-build epoch (1970).
    # Normal default and release builds include the date stores. Both
    # bodies guard createLFN before testing FsDateTime::callback.
    if gh_release or actual["read_only"].get(LFN) == DATED_LFN:
        wifi = dict(wifi, read_only={**wifi["read_only"], LFN: DATED_LFN})
    check_entry(prefixes["routes"], wifi["definitions"], entries)
    for key, value in actual.items():
        require(value == wifi[key], f"Requalify Wi-Fi suffix: changed {key}")


def ceilings(suffix, stack):
    for name, key, prefix, ceiling in (
        ("Wi-Fi fatal measurement", "wifi_measure", 2784, 7504),
        ("Wi-Fi fatal raster", "wifi", 2832, 7552),
    ):
        require(prefix + suffix == ceiling, f"{name}: preserve the approved prefix limit")
        require(stack - ceiling >= 1536, f"{name}: insufficient render stack reserve")
        yield name, key, ceiling


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description="Print a candidate Wi-Fi inventory for manual requalification")
    parser.add_argument("audit", type=Path)
    args = parser.parse_args()
    linked = json.loads((args.audit / "stack/candidate/default/wifi-prefixes.json").read_bytes())
    entries, candidate = inventory(args.audit, linked)
    check_entry(linked["routes"], candidate["definitions"], entries)
    candidate["prefixes"] = json.loads(Path(__file__).with_name("data").joinpath("wifi.json").read_bytes())["prefixes"]
    print(json.dumps(candidate, indent=2))
