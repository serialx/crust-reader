"""Freeze host allocation calls and SDK effects without saving request contents."""
import argparse
import pathlib
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("archive", type=pathlib.Path)
parser.add_argument("out", type=pathlib.Path)
parser.add_argument("--compare", type=pathlib.Path)
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
root = pathlib.Path(__file__).resolve().parents[3]
paths = ("test/sync_extensions/freeze", "test/sync_extensions/stubs", "src/clippings",
         "lib/KOReaderSync", "lib/Memory", "rust/crates/xp-ffi/include", "test", "test/sdfont_legacy/abi", "test/reader_lifecycle")
subprocess.run(["c++", "-std=c++20", "-O1", "-UNDEBUG", "-DXP_APP_TEST", "-DXP_CLIPPING_TEST",
                "-DXP_FFI_HOST_EXTERNAL_HEAP", "-DXP_SD_FONT_CATALOG", *["-I" + p for p in paths],
                "test/sync_extensions/freeze/Physical.cpp", "test/cmake/xp_ffi_host.cpp",
                "lib/KOReaderSync/KOReaderSyncClient.cpp", "src/sync/SyncRequest.cpp",
                str(args.archive.resolve()), "-o", str(out / "probe")], cwd=root, check=True)
data = subprocess.check_output([out / "probe"]).splitlines()
assert len(data) == 28


def compare(before, after):
    return len(before) == len(after) and all(a.split() == b.split() for a, b in zip(before, after))


for case, line in enumerate(data):
    for i, event in enumerate(line.split()):
        changed = line.split()
        changed[i] = event[:1] + str(int(event[1:]) + 1).encode()
        planted = list(data)
        planted[case] = b" ".join(changed)
        assert not compare(data, planted)
    events = line.split()
    for i in range(1, len(events)):
        if events[i - 1] != events[i]:
            swapped = events.copy()
            swapped[i - 1], swapped[i] = swapped[i], swapped[i - 1]
            planted = list(data)
            planted[case] = b" ".join(swapped)
            assert not compare(data, planted)
if args.compare:
    reference = args.compare.read_bytes().splitlines()
    if not compare(reference, data):
        raise SystemExit("allocation or wire operation changed at cases " +
                         str([i for i, (a, b) in enumerate(zip(reference, data)) if a != b]))
(out / "effects").write_bytes(b"\n".join(data) + b"\n")
