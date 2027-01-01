"""Build the product's Mac handler fixture with the new socket boundary."""
from pathlib import Path
import os
import shutil
import subprocess as sp
import sys
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test/web_wire'))
import production


def build(out):
    out.mkdir(parents=True, exist_ok=True)
    os.environ.update(RUSTUP_TOOLCHAIN="1.99.1", CARGO_NET_OFFLINE="true", CARGO_PROFILE_RELEASE_LTO="false")
    kit = Path.home() / 'pio-slots'
    sp.run([kit / 'slot-hybrid/penv/bin/python3', 'scripts/build_html.py', '--output-root',
            out / 'generated/web'], cwd=ROOT, stdout=sp.DEVNULL, check=True)
    shutil.copyfile(HERE / "Loopback.inc", out / "Loopback.inc")
    sp.run(["rustc", "--edition=2024", "--crate-type=lib", "--emit=obj", "-Ccodegen-units=1", "-Cpanic=abort",
            HERE / "ports.rs", "-o", out / "ports.o"], check=True)
    with ZipFile(ROOT / "test/web_wire/legacy/transport.zip") as archive:
        for name in ["src/libsha1/libsha1.c", "src/libsha1/libsha1.h"]:
            archive.extract(name, out)
    for name, src in [('sha', out/'src/libsha1/libsha1.c'), ('digest', ROOT/'test/web_wire/digest.c')]:
        sp.run(['cc', '-c', '-I' + str(out/'src'), src, '-o', out / (name + '.o')], check=True)
    production.build(out, None, loopback=kit / 'crust-offline-kit/host-deps/arduinojson-src/src')


if __name__ == "__main__":
    build(Path(sys.argv[1]).resolve())
