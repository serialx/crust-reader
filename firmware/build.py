#!/usr/bin/env python3
"""Offline reader application build. Never writes a board or a product build tree."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from profiles import BOARDS, write_wiring

WORK = Path(__file__).resolve().parent
ROOT = WORK.parent
HERE = WORK / "board"
SLOTS = Path.home() / "pio-slots"
TOOLS = SLOTS / "slot-hybrid"
PREFIX = str(TOOLS / "packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-")
OUT = WORK / "target/native"
ARCH = ["-march=rv32imc_zicsr_zifencei", "-mabi=ilp32"]
TARGET = "riscv32imc-unknown-none-elf"
CHIP = "esp32c3"
CARGO = ["rustup", "run", "1.101.0", "cargo"]
sys.path[:0] = [str(ROOT / "rust/crates/crust-sim"), str(ROOT / "scripts")]


def offline_sources():
    # Cargo replaces the registry as a whole. Combine the cached
    # dependencies with rust-src's own vendored sysroot dependencies.
    sysroot = subprocess.check_output([*CARGO[:3], "rustc", "--print", "sysroot"], text=True).strip()
    library = Path(sysroot) / "lib/rustlib/src/rust/library"
    locks = (WORK / "Cargo.lock").read_bytes() + (library / "Cargo.lock").read_bytes()
    dest = WORK / "target" / ("vendor-" + hashlib.sha256(locks).hexdigest()[:16])
    if not dest.exists():
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            vendor = Path(tmp) / "vendor"
            subprocess.run([*CARGO, "vendor", "--offline", "--locked", "--versioned-dirs", vendor],
                           stdout=subprocess.DEVNULL, check=True)
            for package in (library / "vendor").iterdir():
                if package.is_dir() and not (vendor / package.name).exists():
                    (vendor / package.name).symlink_to(package)
            vendor.rename(dest)
    return ["--config", 'source.crates-io.replace-with="crust-offline"',
            "--config", f"source.crust-offline.directory={json.dumps(str(dest))}"]


def link(objects, image, flags):
    image.mkdir(parents=True, exist_ok=True)
    args = [*objects, "--wrap=__atomic_compare_exchange_1", "-Tlinkall.x", "-T" + str(HERE / "runtime.x"),
            "-Map=" + str(image / "firmware.map"), "--error-limit=0", "--no-demangle"]
    if CHIP == "esp32s3":
        # rustc drives the Xtensa linker through GCC. Pass ld options
        # explicitly and use the ESP entry point instead of the C runtime.
        # GNU ld needs INSERT *before* the target sections, but after
        # the memory aliases. Split the pinned S3 linkall.x at that point.
        script = OUT / "runtime.x"
        runtime = (HERE / "runtime.x").read_text().replace(
            "KEEP(*(.init_array))", "KEEP(*(.init_array)) KEEP(*(.ctors SORT(.ctors.*)))")
        script.write_text('INCLUDE "esp_hal_config.x"\nINCLUDE "memory.x"\nINCLUDE "alias.x"\n' +
                          runtime + (HERE / "mapped.x").read_text() + (HERE / "s3.x").read_text() +
                          'INCLUDE "esp32s3.x"\nINCLUDE "hal-defaults.x"\nINCLUDE "esp_idf_boot.x"\n')
        args[args.index("-Tlinkall.x"):args.index("-Tlinkall.x") + 2] = ["-T" + str(script)]
        args = ["-nostartfiles", *["-Wl," + a if str(a).startswith(("--wrap=", "-Map=")) else a
                                  for a in args if a not in ("--error-limit=0", "--no-demangle")]]
    else:
        args.append("-T" + str(HERE / ("c61.x" if CHIP == "esp32c61" else "mapped.x")))
    for name in ["stdc++", "supc++", "c", "m", "gcc", "nosys"]:
        archive = subprocess.check_output([PREFIX + "g++", *ARCH, f"-print-file-name=lib{name}.a"],
                                          text=True).strip()
        archive = Path(archive).resolve(strict=True)
        if name == "c":
            # esp-hal owns the stack canary and its failure handler.
            local = OUT / "libc.a"
            if not local.exists() or local.stat().st_mtime < archive.stat().st_mtime:
                shutil.copyfile(archive, local)
                subprocess.run([PREFIX + "ar", "d", local, "libc_a-stack_protector.o"], check=True)
            archive = local
        args.append(archive)
    recipe = OUT / "link.txt"
    content = "".join(f"{arg}\n" for arg in args)
    if not recipe.exists() or recipe.read_text() != content:
        recipe.write_text(content)
    linker = []
    if CHIP != "esp32s3":
        linker = ["-C", f"linker={HERE / 'order.py'}", "-C", "linker-flavor=ld.lld"]
    subprocess.run([*CARGO, "rustc", *flags, "-p", "crust-board", "--bin", "crust-board", "--",
                    *linker], check=True)
    elf = image / "firmware.elf"
    shutil.copyfile(WORK / "target" / TARGET / "release/crust-board", elf)
    subprocess.run([TOOLS / "penv/bin/python3", TOOLS / "packages/tool-esptoolpy/esptool.py",
                    "--chip", CHIP, "elf2image", "--use-segments", "--elf-sha256-offset", "0xb0",
                    "--flash-mode", "dio", "--flash-size", "16MB",
                    "--flash-freq", "80m", "-o", image / "firmware.bin", elf], check=True)
    if image.name in BOARDS:
        if (image / "firmware.bin").stat().st_size > BOARDS[image.name].ceiling:
            raise SystemExit("image exceeds the board release ceiling")
        return
    for name in ["bootloader.bin", "partitions.bin"]:
        shutil.copyfile(Path("/tmp/crust/keep/base-join81/default") / name, image / name)
    if (image / "firmware.bin").stat().st_size > 6553600:
        raise SystemExit("image exceeds application slot")


def select(profile):
    global TARGET, PREFIX, ARCH, OUT, CHIP
    if profile not in BOARDS:
        return
    CHIP = BOARDS[profile].chip
    OUT = OUT / profile
    os.environ["CRUST_NATIVE"] = str(OUT)
    os.environ["XP_I18N_EEGO_A4"] = str(int(profile == "eego_a4"))
    if CHIP == "esp32c61":
        TARGET = "riscv32imac-unknown-none-elf"
        ARCH = ["-march=rv32imac_zicsr_zifencei", "-mabi=ilp32"]
    else:
        TARGET = "xtensa-esp32s3-none-elf"
        PREFIX = str(TOOLS / "packages/toolchain-xtensa-esp-elf/bin/xtensa-esp32s3-elf-")
        ARCH = ["-mlongcalls", "-mtext-section-literals"]
        CARGO[2] = "esp-1.100"
        root = Path.home() / ".rustup/toolchains/esp-1.100"
        os.environ["PATH"] = str(next(root.glob("xtensa-esp-elf/*/xtensa-esp-elf/bin"))) + os.pathsep + os.environ["PATH"]
        os.environ["LIBCLANG_PATH"] = str(next(root.glob("xtensa-esp32-elf-clang/*/esp-clang/lib")))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", choices=["client_probe", "client_loopback", "default", "device_control", "ui_oracle", "ble_scan", "card_check", *BOARDS], nargs="?", default="default")
    parser.add_argument("--power-trace", action="store_true", help="Count idle wakes in a test image")
    args = parser.parse_args()
    if args.power_trace and args.profile == "default":
        parser.error("--power-trace needs a test profile")
    os.chdir(WORK)
    select(args.profile)
    os.environ.update(CARGO_HOME=str(SLOTS / "slot-embassy/cargo"), PYTHON=sys.executable,
                      CARGO_BUILD_JOBS="3", RUSTC_BOOTSTRAP="1", PYTHONDONTWRITEBYTECODE="1")
    # Match scripts/git_branch.py. esp_app_desc includes a UTC timestamp.
    os.environ["SOURCE_DATE_EPOCH"] = "0"
    OUT.mkdir(parents=True, exist_ok=True)
    # Cargo hashes rustflags into each crate identifier. Pass the checkout
    # path to rustc after that step to keep both identifiers and DWARF stable.
    os.environ["RUSTC_WRAPPER"] = str(WORK / "remap.sh")
    flags = ["--offline", "--locked", "--target", TARGET, "--release", "-Zbuild-std=core,alloc",
             *offline_sources()]
    if args.profile in BOARDS:
        write_wiring(args.profile, OUT)
        flags.append("--no-default-features")
    if args.profile != "default":
        flags += ["--features", args.profile + (",power-trace" if args.power_trace else "")]
    messages = subprocess.check_output([*CARGO, "build", *flags, "-p", "crust-board", "--lib",
                                        "--message-format=json-render-diagnostics"], text=True)
    keys, = (Path(m["out_dir"]) for m in map(json.loads, messages.splitlines())
             if m["reason"] == "build-script-executed" and "/xp-core/" in m["out_dir"])
    from guest import compile_guest
    profile = "device_control" if args.profile == "card_check" else args.profile
    objects = compile_guest(keys, profile, PREFIX, ARCH)
    link(objects, WORK / "target" / args.profile, flags)


if __name__ == "__main__":
    main()
