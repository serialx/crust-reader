"""Build the C3 compatibility image with the offline toolchain."""
import os
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parent
os.chdir(root)
os.environ["SOURCE_DATE_EPOCH"] = "0"
target = "riscv32imc-unknown-none-elf"
out = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
subprocess.run(["rustup", "run", "1.100", "cargo", "rustc", "--locked", "--offline",
                "--target", target, "--release", "--example", "probe",
                "--features", "probe", *sys.argv[1:], "--", "-C", "link-arg=-Tlinkall.x"],
               check=True)
tools = Path.home() / "pio-slots/slot-hybrid"
elf = out / target / "release/examples/probe"
subprocess.run([tools / "penv/bin/python3", tools / "packages/tool-esptoolpy/esptool.py",
                "--chip", "esp32c3", "elf2image", "--use-segments", "--elf-sha256-offset", "0xb0",
                "--flash-mode", "dio", "--flash-size", "16MB", "--flash-freq", "80m",
                "-o", out / "probe.bin", elf], check=True)
