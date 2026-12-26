"""Compare the firmware lookup with a fresh dump of J5B's generated offsets."""
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def generate(script, out):
    out.mkdir()
    subprocess.run([sys.executable, script, "lib/I18n/translations", out,
                    "--strip-unused", "--exclude-eego-a4"], cwd=ROOT,
                   stdout=subprocess.DEVNULL, check=True)
    return (out / "i18n_generated.rs").read_text()


def parent_dump(source):
    blobs = {code: bytes.fromhex(data.replace("\\x", "")) for code, data in
             re.findall(r'static STRINGS_(\w+): &\[u8\] = b"(.*?)";', source)}
    tables = re.findall(r'static OFFSETS_(\w+): \[u16; STRING_COUNT\] = \[(.*?)\];', source, re.S)
    assert tables and tables[0][0] == "EN"
    records = bytearray()
    for code, body in tables + [tables[0]]:
        offsets = [int(n) for n in re.findall(r"\d+", body)]
        for raw in offsets + [None, None]:
            text = b"???"
            if raw is not None:
                blob = blobs["EN" if raw & 0x8000 else code]
                start = raw & 0x7fff
                text = blob[start:blob.index(0, start)]
            records.extend(struct.pack("<I", len(text)))
            records.extend(text)
    return records


class Index(unittest.TestCase):
    def test_firmware_index(self):
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            parent = generate(HERE / "gen_i18n_ab47132e7.py.txt", out / "parent")
            current = generate(ROOT / "scripts/gen_i18n.py", out / "product")
            self.assertEqual(parent.split("static STRINGS_", 1)[0],
                             current.split("static STRINGS_", 1)[0])
            lookup = (ROOT / "rust/crates/xp-core/src/i18n.rs").read_text()
            (out / "main.rs").write_text(lookup + """
use std::io::Write;

fn main() {
    let mut out = std::io::stdout().lock();
    for language in (0..LANGUAGE_COUNT).chain([u8::MAX]) {
        for id in (0..=STRING_COUNT as u16).chain([u16::MAX]) {
            // SAFETY: get returns a static NUL-terminated string, including on fallback.
            let text = unsafe { CStr::from_ptr(get(language, id)) }.to_bytes();
            out.write_all(&(text.len() as u32).to_le_bytes()).unwrap();
            out.write_all(text).unwrap();
        }
    }
}
""")
            subprocess.run(["rustc", "--edition=2021", "-Adead_code", "main.rs"], cwd=out,
                           env=dict(os.environ, OUT_DIR=str(out / "product")), check=True)
            actual = subprocess.check_output([out / "main"])
            expected = parent_dump(parent)
            if expected != actual:
                first = next((i for i, (a, b) in enumerate(zip(expected, actual)) if a != b),
                             min(len(expected), len(actual)))
                self.fail(f"J5B text or length differs at dump byte {first}")


if __name__ == "__main__":
    unittest.main()
