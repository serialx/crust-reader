"""Compare event order and complete synthetic card snapshots, including failures."""
import struct
import subprocess
import sys
from dataclasses import dataclass, replace
from itertools import zip_longest

ROOT = "/sleep.bmp"
TMP = ROOT + ".tmp"
PXC = ROOT + ".pxc.tmp"
BAK = ROOT + ".bak"
OLD = b"\x11\x22"


@dataclass(frozen=True)
class Case:
    name: str
    path: str
    panel: int = 0
    orientation: int = 0
    crop: int = 0
    mode: int = 3
    bands: int = 0
    width: int = 17
    height: int = 3
    length: int = 33
    initial: int = 0
    damage: int = 0
    selection: int = 1
    cover: int = 1
    faults: tuple = ()

    def wire(self, i):
        return " ".join(map(str, (i, self.panel, self.orientation, self.crop, self.mode,
                                  self.bands, self.width, self.height, self.length, self.initial,
                                  self.damage, self.selection, self.cover, self.path, *self.faults, 0)))


def fits():
    for panel, (w, h) in enumerate(((792, 528), (800, 480))):
        for orientation in range(4):
            sw, sh = (w, h) if orientation % 2 else (h, w)
            for crop in range(2):
                for cover in range(2):
                    for width, height in [
                        (17, 3), (1, 1), (sw, sh), (sw - 1, sh - 1), (sw + 1, sh),
                        (sw, sh + 1), (2 * sw, 2 * sh), (1701, 571), (661, 1593),
                        (1, 32767), (32767, 1), (32767, 32766), (1711, 1217),
                    ]:
                        name = f"panel{panel}.turn{orientation}.crop{crop}.cover{cover}.{width}x{height}"
                        yield Case(name, "fit", panel, orientation, crop, width=width, height=height, cover=cover)


def starts(suite):
    if suite == "fit":
        return list(fits())
    if suite == "copy":
        base = Case("copy", "/art.BmP", length=4113)
        return [
            base, Case("resident", "/art.bmp", bands=1),
            Case("overlay", "/a.BMP", mode=7), Case("overlay-png", "/a.PnG", bands=1, mode=8),
            Case("same", ROOT), Case("same-overlay", "/sleep-overlay.bmp", mode=7),
            Case("same-png", "/sleep-overlay.png", mode=8), Case("skip", "/a.png"),
            Case("empty", "/empty.bmp", length=0), Case("block", "/block.bmp", length=2048),
            Case("clean", "/a.bmp", initial=3), Case("backup", "/a.bmp", initial=4),
            Case("absent", "/a.bmp", initial=1), Case("recover", "/a.bmp", initial=2),
        ]
    base = Case("convert", "/art.JpEg")
    return [
        base, replace(base, name="resident", bands=1, mode=7),
        replace(base, name="white", bands=1, selection=2),
        replace(base, name="absent", initial=1), replace(base, name="recover", initial=2),
        replace(base, name="clean", initial=3), replace(base, name="backup", initial=4),
        Case("crop-X", "/a.jpg", crop=1, width=1701, height=571),
        Case("crop-Y", "/a.jpg", panel=1, orientation=3, crop=1, width=661, height=1593, bands=1),
        Case("scale", "/a.jpg", orientation=1, width=1711, height=1217),
        Case("sector", "/a.jpg", width=512, height=35, bands=1),
        # All four packed lanes, every BMP padding length and both sides of alignment.
        *[Case(f"width{n}", "/a.jpg", width=n, height=5, panel=n % 2, orientation=n % 4,
               bands=n % 2) for n in range(1, 34)],
        *[replace(base, name=f"invalid{i}", damage=i) for i in range(1, 5)],
    ]


def run(binary, cases, fault=0):
    commands = "".join(c.wire(i) + "\n" for i, c in enumerate(cases))
    output = subprocess.run([binary, str(fault)], text=True, input=commands, stdout=subprocess.PIPE,
                            check=True, timeout=30).stdout
    traces = []
    for line in output.splitlines():
        if line.startswith("@ "):
            assert line == f"@ {len(traces)}"
            traces.append([])
        else:
            traces[-1].append(line)
    if len(traces) != len(cases) or not all(traces):
        raise ValueError("incomplete driver output")
    return traces


def short(line):
    if line.startswith(("file ", "bytes ")):
        return " ".join(line.split()[:3])
    return line


def first(left, right):
    for pos, (a, b) in enumerate(zip_longest(left, right, fillvalue="EOF"), 1):
        if a == b:
            continue
        message = f"event {pos}: {short(a)} -> {short(b)}"
        if a.startswith(("file ", "bytes ")) and short(a) == short(b):
            old, new = (bytes.fromhex(row.split()[3]) for row in (a, b))
            at = next(i for i, pair in enumerate(zip(old, new)) if pair[0] != pair[1])
            message += f" at byte {at} ({old[at]:02x} -> {new[at]:02x})"
        return pos, a.split()[0], b.split()[0], message
    return None


def points(trace):
    for line in trace:
        fields = line.split()
        if len(fields) == 6 and fields[4].startswith("#"):
            yield int(fields[4][1:]), fields[0], fields[1], int(fields[2]), fields[3]


def fail(case, index):
    return replace(case, name=f"{case.name}/{index}", faults=case.faults + (index,))


def variants(case, trace, after=0):
    for index, op, path, n, dest in points(trace):
        if index <= after:
            continue
        yield fail(case, index)
        if op in ("read", "write"):
            yield fail(case, -index)


def at(trace, op, path=None, value=None, dest=None):
    return next(i for i, kind, name, size, to in points(trace)
                if kind == op and (path is None or name == path) and (value is None or value == size)
                and (dest is None or dest == to))


def card(trace):
    files = {}
    for line in trace:
        if line.startswith("file "):
            _, path, length, data = line.split()
            files[path] = b"" if data == "-" else bytes.fromhex(data)
            assert len(files[path]) == int(length)
    return files


def bmp(w, h):
    """Independent wire specification for the generated pixel levels."""
    stride = (w + 15) // 16 * 4
    pixels = bytearray(stride * h)
    for y in range(h):
        for x in range(w):
            pixels[y * stride + x // 4] |= ((x + 3 * y) % 4) << (6 - 2 * (x % 4))
    file = struct.pack("<2sIHHI", b"BM", 70 + len(pixels), 0, 0, 70)
    info = struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 2, 0, len(pixels), 2835, 2835, 4, 4)
    palette = bytes(v for shade in (0, 85, 170, 255) for v in (shade, shade, shade, 0))
    return file + info + palette + pixels


def expect(trace, *prefixes):
    rest = iter(trace)
    for p in prefixes:
        if not any(line == p or line.startswith(p + " ") for line in rest):
            raise ValueError(f"missing ordered event {p}")


def f32(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


def expected_fit(case):
    sw, sh = ((792, 528), (800, 480))[case.panel]
    if not case.orientation % 2:
        sw, sh = sh, sw
    w, h = case.width, case.height
    x = y = 0
    cx = cy = 0.
    if case.cover and case.crop and (w > sw or h > sh):
        ratio, screen = f32(w / h), f32(sw / sh)
        if ratio > screen:
            cx = f32(1 - f32(screen / ratio))
        else:
            cy = f32(1 - f32(ratio / screen))
        w, h = sw, sh
    else:
        scale = min(f32(sw / w), f32(sh / h), 1)
        w = min(sw, max(1, int(f32(w * scale))))
        h = min(sh, max(1, int(f32(h * scale))))
        x, y = (sw - w) // 2, (sh - h) // 2
    bx, by = struct.unpack("<II", struct.pack("<ff", cx, cy))
    return f"fit {x} {y} {w} {h} {bx:08x} {by:08x}", w, h


def check_start(suite, c, trace):
    if suite == "fit":
        assert trace[-1] == expected_fit(c)[0] + " 1 1", c.name
        return
    files = card(trace)
    if c.name == "skip":
        assert files[ROOT] == OLD and not any(t.startswith(("result", "save")) for t in trace)
        return
    if c.damage:
        expect(trace, "damage", "error", "remove " + PXC, "remove " + TMP, "result 1")
        assert files[ROOT] == OLD and PXC not in files and TMP not in files
        return
    if suite == "copy":
        dest = "/sleep-overlay." + c.path[-3:].lower() if c.mode in (7, 8) else ROOT
        assert files[dest] == bytes((i * 31 + 17) & 255 for i in range(c.length))
        assert files.get(PXC) == (None if c.initial == 3 else b"\xfe")
        if dest != c.path:
            expect(trace, "buffer.alloc - 2048", "open.read", "open.write", "close " + dest + ".tmp",
                   "rename " + dest + ".tmp")
            assert dest + ".tmp" not in files
        else:
            assert not any(t.startswith("buffer.alloc") for t in trace)
        if dest != ROOT:
            expect(trace, "invalidate " + dest, f"save - {c.mode}", "result 0", f"mode {c.mode} {c.mode}")
            assert "/.crosspoint/sleep_first.bmp" in files
            return
    else:
        placement, w, h = expected_fit(c)
        expect(trace, placement + " 0 0")
        assert files[ROOT] == bmp(w, h), c.name
        assert PXC not in files and TMP not in files
        expect(trace, "open.write " + PXC, "close " + PXC, "open.read " + PXC,
               "open.write " + TMP, "close " + TMP, "rename " + TMP, "remove " + PXC, "remove " + TMP)
        assert any(line.startswith("clear ") for line in trace) == (not c.bands)
    expect(trace, "invalidate " + ROOT, "remove /.crosspoint/sleep_first.bmp",
           "remove /.crosspoint/sleep_last.bmp", "custom", "save - 2", "result 0", "mode 2 2")
    assert "/.crosspoint/keep.bmp" in files and "/.crosspoint/sleep_other.BMP" in files
    assert BAK not in files


def single_cases(suite, starts_by_name):
    for c, trace in starts_by_name.values():
        if c.name == "sector":
            # The stage crosses 4096 here. Small images below cover every BMP row.
            for i, op, path, _, _ in points(trace):
                if op == "write" and path == PXC:
                    yield fail(c, i)
                    yield fail(c, -i)
        if c.name in (suite, "resident", "white", "recover", "overlay", "overlay-png", "absent", "clean", "backup"):
            yield from variants(c, trace)


def follow_up(suite, starts_by_name, singles):
    # Reach the branches visible only after a first failure. Refuse the next
    # allocation too, or fail the rollback/cleanup itself. Bound the fan-out
    # to the canonical root cases and the two confirmation policies.
    for c, trace in singles:
        key = c.name.split("/")[0]
        if key not in (suite, "resident", "white"):
            continue
        n = abs(c.faults[0])
        initial = starts_by_name[key][1]
        _, op, path, size, _ = next(p for p in points(initial) if p[0] == n)
        retry = "release 0 0" in trace
        fallback = op == "rust.alloc" and size == 4096
        rollback = op == "rename" or (op == "remove" and path == BAK)
        for index, kind, dest, _, _ in points(trace):
            if index <= n:
                continue
            if retry or fallback or rollback or (kind == "remove" and dest in (PXC, TMP)):
                yield fail(c, index)
                if kind in ("write", "read"):
                    yield fail(c, -index)


def check_faults(suite, records):
    def injected(name, op, path=None, size=None, partial=False):
        c, trace = records[name]
        n = at(trace, op, path, size)
        return records[fail(c, -n if partial else n).name]

    def check_no_commit(trace):
        assert not any(t.startswith(("custom ", "invalidate ", "save ")) for t in trace)
        assert card(trace)[ROOT] == OLD

    _, trace = injected(suite, "save")
    expect(trace, "custom", "save", "result 0", "mode 2 3")
    _, trace = injected(suite, "buffer.alloc")
    expect(trace, "result 2 0", "popup.buffer 3")
    check_no_commit(trace)
    _, trace = injected(suite, "handle.alloc")
    expect(trace, "result 1 0")
    check_no_commit(trace)
    _, trace = injected(suite, "write", TMP, partial=True)
    expect(trace, "remove " + TMP, "result 1")
    check_no_commit(trace)
    _, trace = injected(suite, "read", PXC if suite == "convert" else "/art.BmP")
    expect(trace, "result 1")
    check_no_commit(trace)
    close = injected(suite, "close", TMP)
    expect(close[1], "result 0" if suite == "copy" else "result 1")
    if suite == "convert":
        check_no_commit(close[1])
        _, failed_size = injected(suite, "size", PXC)
        expect(failed_size, "size " + PXC, "error", "remove " + PXC, "remove " + TMP, "result 1")
        check_no_commit(failed_size)
        _, stage = injected(suite, "rust.alloc", size=4096)
        expect(stage, "write " + PXC + " 5", "write " + PXC + " 5", "write " + PXC + " 5", "result 0")
        assert card(stage)[ROOT] == bmp(17, 3)
        for op in ("rust.alloc", "probe.memory", "decode.memory"):
            _, trace = injected(suite, op)
            expect(trace, "result 2")
            check_no_commit(trace)
    rename = injected(suite, "rename", TMP)
    check_no_commit(rename[1])
    expect(rename[1], "rename " + TMP, "rename " + BAK, "result 1")
    if suite == "convert":
        assert card(rename[1])[TMP] == bmp(17, 3)
    else:
        assert TMP not in card(rename[1])
    _, rollback = injected(rename[0].name, "rename", BAK)
    assert ROOT not in card(rollback) and card(rollback)[BAK] == OLD
    retry = injected("resident", "buffer.alloc")
    expect(retry[1], "release", "buffer.alloc", "save", "result 0 1")
    second = [i for i, op, *_ in points(retry[1]) if op == "buffer.alloc"][1]
    _, refused = records[fail(retry[0], second).name]
    expect(refused, "release", "result 2 1", "confirmation", "restore", "publish 0 1", "retry 1")
    check_no_commit(refused)
    return close, rename, injected(suite, "buffer.alloc"), retry


def compare_batch(binary, batch):
    if not batch:
        return
    actual = run(binary, [c for c, _ in batch])
    for (c, expected), observed in zip(batch, actual):
        diff = first(expected, observed)
        if diff:
            raise SystemExit(f"live mismatch {c.name} {diff[-1]}")


def main(suite, reference, live, planted):
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    if suite not in ("fit", "copy", "convert"):
        raise SystemExit("Unknown suite")
    records = {}

    def check(cases):
        batch = list(zip(cases, run(reference, cases)))
        for c, expected in batch:
            assert c.name not in records
            records[c.name] = (c, expected)
            if not c.faults:
                check_start(suite, c, expected)
            else:
                hits = [int(t.split()[-2][1:]) for t in expected
                        if " #" in t and not t.endswith(" 0")]
                assert hits == [abs(i) for i in c.faults], c.name
        compare_batch(live, batch)
        return batch

    baseline = check(starts(suite))
    if suite == "fit":
        faults = [(1, baseline[0], 3, "fit", "fit"),
                  (2, records["panel0.turn0.crop1.cover1.1701x571"], 3, "fit", "fit"),
                  (15, records["panel0.turn0.crop0.cover0.1711x1217"], 3, "fit", "fit")]
    else:
        originals = records.copy()
        singles = check(list(single_cases(suite, originals)))
        doubles = check(list(follow_up(suite, originals, singles)))
        # The restore path needs two refusals before it is reachable.
        triples = check([fail(c, i) for c, trace in doubles for i, op, *_ in points(trace)
                         if i > abs(c.faults[-1]) and op in ("confirmation", "transfer", "restore")])
        print(f"{suite}: {len(baseline)} initial, {len(singles)} single, "
              f"{len(doubles)} double and {len(triples)} triple failures")
        close, rename, refused, retry = check_faults(suite, records)
        if suite == "copy":
            faults = [(3, baseline[0], 3, "buffer.alloc", "buffer.alloc"),
                      (4, close, 23, "backup.name", "remove"),
                      (5, rename, 33, "remove", "close"),
                      (6, refused, 5, "result", "result"),
                      (7, baseline[0], 31, "invalidate", "custom")]
        else:
            faults = [(8, baseline[0], 38, "bytes", "bytes"),
                      (9, baseline[0], 40, "bytes", "bytes"),
                      (10, baseline[0], 44, "bytes", "bytes"),
                      (11, rename, 67, "result", "remove"),
                      (12, baseline[0], 77, "custom", "save"),
                      (13, retry, 39, "release", "result"),
                      (14, records["crop-X"], 9, "fit", "fit")]
    print(f"{suite}: {len(records)} cases, {sum(len(t) for _, t in records.values())} events equal")
    for number, (case, expected), position, before, after in faults:
        [changed] = run(planted, [case], number)
        diff = first(expected, changed)
        if not diff:
            raise SystemExit(f"fault {number} escaped")
        print(f"fault {number} {case.name} {diff[-1]}")
        offset = {8: 22, 9: 4, 10: 5}.get(number)
        if offset is not None and f"at byte {offset} " not in diff[-1]:
            raise SystemExit("unexpected first differing byte")
        if diff[:3] != (position, before, after):
            raise SystemExit("unexpected first difference")


if __name__ == "__main__":
    main(*sys.argv[1:])
