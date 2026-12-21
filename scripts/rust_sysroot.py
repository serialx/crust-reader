"""Check the selected rustup toolchain and prime Cargo for offline firmware builds."""

import argparse
import os
from pathlib import Path
import subprocess

WORKSPACE = Path(__file__).resolve().parents[1] / "rust"


def library(toolchain):
    sysroot = subprocess.check_output(
        ["rustc", *toolchain, "--print", "sysroot"], cwd=WORKSPACE, text=True,
        env={**os.environ, "RUSTUP_AUTO_INSTALL": "0"},
    ).strip()
    path = Path(sysroot) / "lib/rustlib/src/rust/library"
    if not all((path / name).is_file() for name in ("Cargo.toml", "Cargo.lock")):
        raise FileNotFoundError("missing rust-src or its Cargo.lock; see docs/contributing/rust.md")
    return path


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=["riscv32imc-unknown-none-elf", "riscv32imac-unknown-none-elf"])
    args = parser.parse_args()
    # Cargo build checks dependencies for both the host and the firmware target
    # before compiling. A target-only fetch misses host matches such as cpufeatures.
    for root in (library([]), WORKSPACE):
        subprocess.run(
            ["cargo", "fetch", "--locked", "--target", args.target, "--target", "host-tuple",
             "--manifest-path", root / "Cargo.toml"],
            cwd=WORKSPACE, check=True, env={**os.environ, "RUSTC_BOOTSTRAP": "1"},
        )
