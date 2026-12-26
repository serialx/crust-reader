"""Run the parity probes on the same public StarDict entries as the UI cases."""
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ui_screens"))
from fixtures import prepare_base


def definitions(kind):
    with tempfile.TemporaryDirectory() as tmp:
        case = Path(tmp)
        prepare_base(case, kind)
        base = case / "assets" / "Oracle" / "Oracle"
        index = base.with_suffix(".idx").read_bytes()
        data = base.with_suffix(".dict").read_bytes()
        while index:
            _, record = index.split(b"\0", 1)
            start, length = struct.unpack_from(">II", record)
            yield data[start:start + length].decode()
            index = record[8:]


if __name__ == "__main__":
    entries = [*definitions("reader"), *definitions("reader-long-definition")]
    assert entries
    subprocess.run([sys.argv[1], *entries], check=True)
