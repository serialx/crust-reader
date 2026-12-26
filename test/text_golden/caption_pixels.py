"""Compare caption records with fd624d61d, SDK 91af3399f.

Each frame header contains panel width/height, kind, orientation, polarity,
help flag, logical rect, active clip and input labels. Each cut records font,
limit, measured input/output widths, UTF-8 length and fitted text. The pixels
line gives the number of raw physical bytes immediately following it.
"""
import gzip
from pathlib import Path
import subprocess
import sys
import tempfile


def compare(expected, actual):
    count = 0
    while header := expected.readline():
        count += 1
        assert header.startswith(b"frame ")
        line = header
        while True:
            if line != actual.readline():
                raise ValueError(f"caption metadata mismatch at {header!r}, expected {line!r}")
            if line.startswith(b"pixels "):
                break
            line = expected.readline()
            assert line.startswith((b"cut ", b"pixels "))
        length = int(line.split()[1])
        frame = expected.read(length)
        assert len(frame) == length
        if frame != actual.read(length):
            raise ValueError(f"caption pixels differ at {header!r}")
    if actual.read(1) or count != 2 * 4 * 4 * 2 * 2 * 12:
        raise ValueError(f"unexpected frame count after {count} records")


def main(binary, mode="captions"):
    golden = Path(__file__).with_name("captions.golden.gz")
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp) / "captions"
        subprocess.run([binary, mode, output], check=True)
        with gzip.open(golden) as expected, output.open("rb") as actual:
            compare(expected, actual)
        with output.open("r+b") as data:
            while not data.readline().startswith(b"pixels "):
                pass
            position = data.tell()
            byte = data.read(1)[0]
            data.seek(position)
            data.write(bytes([byte ^ 1]))
        try:
            with gzip.open(golden) as expected, output.open("rb") as actual:
                compare(expected, actual)
        except ValueError as error:
            assert "pixels differ" in str(error)
        else:
            raise AssertionError("missed planted pixel fault")


if __name__ == "__main__":
    main(*sys.argv[1:])
