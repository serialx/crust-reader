"""Negative controls use temporary files. Require a named assertion, not a build failure."""

import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

import instrument
from corpus import ROOT


def replace(path, old, new):
    source = path.read_text()
    assert source.count(old) == 1, old
    path.write_text(source.replace(old, new))


def rejected(out, test, reason):
    result = subprocess.run([out/"probe", "--exact", test], cwd=out, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if result.returncode != 101 or reason not in result.stdout:
        raise AssertionError(f"{test} missed {reason}\n{result.stdout}")
    print("caught", test, reason)


def planes(out, fonts):
    path = out/"planes"
    clean = path.read_bytes()
    pos = 1348 + 6912
    faults = []
    for name, _, glyphs, groups, _ in fonts:
        n = len(glyphs)
        pos += 4 + 4*n
        start = pos + (2*((n+15)//16)+n if groups else 2*n)
        size, = struct.unpack_from("<H", clean, start)
        if name == "notosans_12_bold":
            lengths = pos + 2*((n+15)//16)
            faults.extend([(pos, 1, "first anchor"), (lengths-2, 1, "stream extent"),
                           (lengths+15, 1, "stream extent"),
                           (start+2, 128, "stream picture")])
        if name == "ubuntu_10_bold":
            faults.append((start+2, 128, "direct picture"))
        pos = start + 2 + size
    assert pos == len(clean) and len(faults) == 5
    try:
        for index, bit, reason in faults:
            corrupt = bytearray(clean)
            corrupt[index] ^= bit
            path.write_bytes(corrupt)
            rejected(out, "all_records_and_pictures", reason)
    finally:
        path.write_bytes(clean)


def mutated_readers(out):
    # Copy only the crate we change. The other workspace members and public
    # fixtures remain available at the same relative paths as the normal build.
    for name in ("src", "scripts", "lib", "test", "rust/vendor", "rust/test", "rust/Cargo.lock",
                 "rust/Cargo.toml", "rust/rust-toolchain.toml"):
        target = out/name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.symlink_to(ROOT/name)
    for crate in (ROOT/"rust/crates").iterdir():
        dest = out/"rust/crates"/crate.name
        dest.parent.mkdir(exist_ok=True)
        if crate.name == "xp-core":
            shutil.copytree(crate, dest, ignore=shutil.ignore_patterns("target"))
        else:
            dest.symlink_to(crate)
    core = out/"rust/crates/xp-core/src"
    replace(core/"font/mod.rs", "if let Some(iv) = intervals.get(3) {",
            "if let Some(iv) = intervals.get(3) { if cp == 127 { return Some(7); }")
    replace(core/"font/raw.rs", "return record.cast::<Glyph>().read();",
            "let mut g=record.cast::<Glyph>().read(); g.advance_x=g.advance_x.min(65534); return g;")
    replace(core/"glyph/source.rs", "!= self.captured_generation", "== u32::MAX")
    replace(core/"glyph/source.rs", "end > self.bitmap_len", "end > self.bitmap_len + 1")
    cache = core/"font/cache.rs"
    replace(cache, "io.log(3, size,", "io.log(30, size,")
    replace(cache, "io.log(9, g.uncompressed_size,", "io.log(90, g.uncompressed_size,")
    replace(cache, "if self.count >= 8", "if self.count >= 7")
    replace(cache, "if group_count < 128", "if group_count < 127")
    replace(cache, "io.log(10, count as u32, written, group_count as u32, missed as u32);\n            return missed;",
            "io.log(100, count as u32, written, group_count as u32, missed as u32);\n            return missed;")
    instrument.compile_host(out, out/"rust", alias=True)
    for name, message in (
        ("all_records_and_pictures", "interval gap"),
        ("cache::single_stream_loans", "single stream allocation order"),
        ("damaged_streams_stay_in_bounds", "bad extent"),
        ("cache::generation_and_record_rejection", "stale generation"),
        ("cache::raw_extent_and_corrupt_stream", "past bitmap extent"),
        ("cache::refused_page_and_partial_group", "request 3"),
        ("cache::hot_and_scratch_refusal", "Log(30)"),
        ("cache::growth_refusal", "Log(30)"),
        ("cache::glyph_and_group_pressure", "pressure trace"),
        ("cache::repeated_style_pressure", "style admission"),
        ("field_limits_and_full_fallback", "65534"),
        ("retained_identity", "retained address classes"),
    ):
        rejected(out, name, message)


def check(out, fonts):
    planes(out, fonts)
    with tempfile.TemporaryDirectory(dir=out) as temp:
        copy = Path(temp)
        for src in out.iterdir():
            if src.name.endswith((".inc", ".h")) or src.name in ("planes", "oracle"):
                shutil.copy(src, copy)
        mutated_readers(copy)
