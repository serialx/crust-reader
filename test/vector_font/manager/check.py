"""Assert the real FreeType manager's rendering parity and shared-face allocation traces."""
import difflib
import json
import hashlib
from pathlib import Path
import subprocess
import sys
import struct
import tempfile

parent, candidate, font = sys.argv[1:]


def av(executable, path, mode, size):
    output = subprocess.check_output([executable, path, str(mode), "--av", str(size)], text=True)
    tag, *values = output.splitlines()[-1].split()
    assert tag == "AV"
    return tuple(map(int, values))


# Noto Sans at 14 pt. Values are in sixteenths of a pixel. Each pair of
# columns is (AV adjustment, GPOS + GDEF requests), manager then CrossPoint.
tables = 121120 + 1702
for mode, before in [(0, -19), (1, 0)]:
    assert av(parent, font, mode, tables) == (before, 0, -19, 1)
    assert av(candidate, font, mode, tables) == (-19, 1, -19, 1)
# A negative size tells the heap double to refuse that exact request.
assert av(candidate, font, 1, -tables) == (0, 1, 0, 1)

# Relocate the public fixture's GPOS table and extend it with zero padding.
# Check the combined limit exactly, one byte over, and GPOS alone over.
with tempfile.TemporaryDirectory() as directory:
    padded = Path(directory) / "padded.ttf"
    for length, result in [(262144 - 1702, (-19, 1)), (262145 - 1702, (0, 0)), (262145, (0, 0))]:
        data = bytearray(Path(font).read_bytes())
        record = 12 + 16
        assert data[record:record + 4] == b"GPOS"
        offset, size = struct.unpack_from(">II", data, record + 8)
        data.extend(bytes(-len(data) % 4))
        struct.pack_into(">II", data, record + 8, len(data), length)
        data.extend(data[offset:offset + size] + bytes(length - size))
        padded.write_bytes(data)
        assert av(candidate, padded, 1, length + 1702) == result * 2


def check_kerning(mode, traces):
    # All four styles, including variants, pressure redraw and replacement.
    values = [-19, -28, -33, -41, -48, -52, -56, -19, -24]
    if mode == 3:
        values.insert(-1, -19)
    if mode == 9:
        values.append(-24)
    old = [0] * len(values)
    if mode in (0, 4, 7):
        old = values
    elif mode == 9:
        old[-2] = -24
    for trace, expected_values in zip(traces, (old, values), strict=True):
        actual = [line for line in trace if line.startswith("KERN ")]
        assert actual == [f"KERN {style} {k}" for k in expected_values for style in range(4)]


results = []
subprocess.run([candidate, font, "0", "--retry"], capture_output=True, check=True)
expected = json.loads(Path(__file__).with_name("shared-faces.json").read_text())
for executable in (parent, candidate):
    for arg, code in (("--close-default", -6), ("--close-moved", -6), ("--close-closed", 0)):
        result = subprocess.run([executable, arg], capture_output=True, text=True)
        assert result.returncode == code, (executable, arg, result.returncode, result.stderr)
        if code:
            assert "impl != nullptr" in result.stderr, result.stderr
for mode, label in enumerate(("small-psram", "stream-prefix", "stream-internal-no-ui", "stream-pressure",
                               "six-mib", "prefix-headroom-equal", "prefix-headroom-plus-one",
                               "internal-headroom-equal", "internal-headroom-minus-one", "large-small-large",
                               "empty", "open-failure", "negative-read", "short-read")):
    traces = []
    for executable in (parent, candidate):
        result = subprocess.run([executable, font, str(mode)], capture_output=True, text=True)
        assert result.returncode == 0, (executable, mode, result.returncode, result.stdout, result.stderr)
        assert not result.stderr, result.stderr
        traces.append(result.stdout.splitlines())
    if mode < 10:
        check_kerning(mode, traces)
    # Compare pixels, metrics, saves and HAL lifetimes in order. A stream
    # keeps one Impl even after close. Only empty and failed opens keep none.
    shared = [[line for line in trace if not line.startswith(("STATE ", "ENTRY ", "TOTAL ", "KERN "))]
              for trace in traces]
    if mode in (0, 4, 7, 12, 13):
        shared[0] = [line.replace("HAL 0 ", "HAL 1 ") for line in shared[0]]
    assert shared[0] == shared[1], "\n".join(difflib.unified_diff(*shared, fromfile="native", tofile="rust"))
    for before, after in zip(*[[line.split(" ") for line in trace if line.startswith("STATE ")]
                                for trace in traces], strict=True):
        assert before[:4] == after[:4] and before[5] == after[5] and before[-1] == after[-1], (before, after)
    # Pin every changed field too, including the sequence of registrations,
    # every allocation checkpoint, peak, and source read and seek totals.
    digest = hashlib.sha256("\n".join(traces[1]).encode()).hexdigest()
    assert digest == expected[mode], (label, digest, traces[1][-1])
    previous = list(map(int, traces[0][-1].split()[1:]))
    total = list(map(int, traces[1][-1].split()[1:]))
    if mode < 10:
        assert total[0] < previous[0] and total[1] < previous[1], (previous, total)
    elif mode in (10, 11):
        assert traces[0] == traces[1]
    else:
        # Failed prefix I/O frees the buffer, then FreeType tries the stream.
        assert previous == [2, 643288, 2, 2, 2, 0]
        assert total == [18, 643288, 2, 2, 10, 10]
    if mode < 10:
        assert any(line.startswith("STATE SCAN ") for line in traces[0])
        assert sum(line.startswith("STATE VARIANT ") for line in traces[0]) == 6
    else:
        assert any(line.startswith("STATE FAILED_RETRY ") for line in traces[0])
    if mode == 3:
        assert any(line.startswith("STATE PRESSURE ") for line in traces[0])
    assert total[2] == total[3], "sources must close after the final face"
    results.append(dict(case=label, requests=total[0], peak=total[1], opens=total[2], closes=total[3],
                        reads=total[4], seeks=total[5], glyphs_equal=True, previous_peak=previous[1]))
print(json.dumps(results, indent=2))
