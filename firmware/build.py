#!/usr/bin/env python3
"""Offline reader application build. Never writes a board or a product build tree."""
import argparse
import datetime
import hashlib
import json
import os
import re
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


def workspace():
    # Native Cargo builds on C3 retain their own manifest, lock and crate IDs.
    return WORK if CHIP == "esp32c3" else WORK / "preview"


def sysroot_map(sysroot):
    # build-std records source paths in panic locations. The accepted C3
    # images use rustup's default spelling, even if the kit lives elsewhere.
    target = Path("/crust-rust")
    if CHIP == "esp32c3":
        target = Path.home() / ".rustup/toolchains" / Path(sysroot).name
    return "" if Path(sysroot) == target else f"{sysroot}={target}"


def offline_sources():
    # Cargo replaces the registry as a whole. Combine the cached
    # dependencies with rust-src's own vendored sysroot dependencies.
    sysroot = subprocess.check_output([*CARGO[:3], "rustc", "--print", "sysroot"], text=True).strip()
    os.environ["CRUST_RUST_PATH_MAP"] = sysroot_map(sysroot)
    library = Path(sysroot) / "lib/rustlib/src/rust/library"
    locks = (workspace() / "Cargo.lock").read_bytes() + (library / "Cargo.lock").read_bytes()
    dest = WORK / "target" / ("vendor-" + hashlib.sha256(locks).hexdigest()[:16])
    if not dest.exists():
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            vendor = Path(tmp) / "vendor"
            subprocess.run([*CARGO, "vendor", "--offline", "--locked", "--versioned-dirs", vendor],
                           stdout=subprocess.DEVNULL, cwd=workspace(), check=True)
            for package in (library / "vendor").iterdir():
                if package.is_dir() and not (vendor / package.name).exists():
                    (vendor / package.name).symlink_to(package)
            vendor.rename(dest)
    return ["--config", 'source.crates-io.replace-with="crust-offline"',
            "--config", f"source.crust-offline.directory={json.dumps(str(dest))}"]


def link(objects, image, flags, scripts):
    image.mkdir(parents=True, exist_ok=True)
    # esp-wifi-sys needs its own printf archive for radio logging. Its %g
    # keeps trailing zeroes and changes JSON on the card and over HTTP.
    # Resolve the guest's formatters to newlib as on the product.
    formatters = ("snprintf", "vsnprintf", "sprintf", "vsprintf")
    runtime_script = (HERE if CHIP == "esp32c3" else workspace()) / "runtime.x"
    args = [*objects, "--wrap=__atomic_compare_exchange_1", *("--wrap=" + f for f in formatters),
            "-Tlinkall.x", "-T" + str(runtime_script),
            "-Map=" + str(image / "firmware.map"), "--error-limit=0", "--no-demangle"]
    if CHIP == "esp32s3":
        # rustc drives the Xtensa linker through GCC. Pass ld options
        # explicitly and use the ESP entry point instead of the C runtime.
        # Like esp_hal_text_radio.x, keep each libgcc pool adjacent
        # to its own instructions, within L32R reach. Keep the code in
        # the same mapped .text segment, after the bootloader's MMU gap.
        text = (scripts / "text.x").read_text()
        pools = 'INCLUDE "esp_hal_text_radio.x"'
        if text.count(pools) != 1:
            raise ValueError("changed Xtensa text layout")
        text = text.replace(pools, pools + "\n" + (HERE / "s3.x").read_text())
        chip = (scripts / "esp32s3.x").read_text().replace('INCLUDE "text.x"', text)
        # GNU ld needs INSERT before its target sections, after the aliases.
        runtime = runtime_script.read_text().replace(
            "KEEP(*(.init_array))", "KEEP(*(.init_array)) KEEP(*(.ctors SORT(.ctors.*)))")
        layout = (scripts / "linkall.x").read_text().replace(
            'INCLUDE "esp32s3.x"', runtime + (HERE / "mapped.x").read_text() + chip)
        script = OUT / "runtime.x"
        if not script.exists() or script.read_text() != layout:
            script.write_text(layout)
        args[args.index("-Tlinkall.x"):args.index("-Tlinkall.x") + 2] = ["-T" + str(script)]
        args = ["-nostartfiles", *["-Wl," + a if str(a).startswith(("--wrap=", "-Map=")) else a
                                  for a in args if a not in ("--error-limit=0", "--no-demangle")]]
    elif CHIP == "esp32c61":
        args.append("-T" + str(HERE / "c61.x"))
    for name in ["stdc++", "supc++", "c", "m", "gcc", "nosys"]:
        archive = subprocess.check_output([PREFIX + "g++", *ARCH, f"-print-file-name=lib{name}.a"],
                                          text=True).strip()
        archive = Path(archive).resolve(strict=True)
        if name == "c":
            # esp-hal owns the stack canary and its failure handler.
            local = OUT / "guest-libc.a"
            if not local.exists() or local.stat().st_mtime < archive.stat().st_mtime:
                symbols = [f"--redefine-sym={f}=__wrap_{f}" for f in formatters]
                subprocess.run([PREFIX + "objcopy", *symbols, archive, local], check=True)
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
    # Xtensa GNU ld includes the NOLOAD MMU and SRAM reservations in
    # PT_LOAD file ranges. Use actual sections there. Packing the ranges
    # would overwrite live IRAM through its DRAM alias and remap DROM.
    packing = [] if CHIP == "esp32s3" else ["--use-segments"]
    subprocess.run([TOOLS / "penv/bin/python3", TOOLS / "packages/tool-esptoolpy/esptool.py",
                    "--chip", CHIP, "elf2image", *packing, "--elf-sha256-offset", "0xb0",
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
    # Internal heap, reclaimed loader RAM and PSRAM. C3 has two regions.
    os.environ["ESP_ALLOC_CONFIG_MAX_REGIONS"] = "3"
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


def development_version(root):
    # git archive expands this file. In a worktree use the current HEAD.
    revision = (root / "firmware/revision").read_text().strip()
    if revision == "$Format:%H$":
        revision = subprocess.check_output(["git", "-C", root, "rev-parse", "HEAD"], text=True).strip()
    if not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("expected a Git commit for the development image")
    return "2.1.0-crust.11-dev-" + revision[:9]


def card_year(release, epoch):
    # Match SdFat's __DATE__, including reproducible releases and the
    # product's epoch-zero check builds. GCC uses UTC for an explicit epoch.
    if not release:
        return 1970
    if epoch is None:
        return datetime.date.today().year
    return datetime.datetime.fromtimestamp(int(epoch), datetime.timezone.utc).year


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", choices=["client_probe", "client_loopback", "default", "device_control", "ui_oracle", "ble_scan", "card_check", *BOARDS], nargs="?", default="default")
    parser.add_argument("--power-trace", action="store_true", help="Count idle wakes in a test image")
    parser.add_argument("--release", action="store_true", help="stamp new files with 1 January of this build year")
    args = parser.parse_args()
    if args.power_trace and args.profile == "default":
        parser.error("--power-trace needs a test profile")
    os.chdir(WORK)
    select(args.profile)
    os.environ.update(CARGO_HOME=str(SLOTS / "slot-embassy/cargo"), PYTHON=sys.executable,
                      CARGO_BUILD_JOBS="3", RUSTC_BOOTSTRAP="1", PYTHONDONTWRITEBYTECODE="1")
    # Read the requested card year before pinning esp_app_desc's timestamp.
    os.environ["CRUST_CARD_YEAR"] = str(card_year(args.release, os.environ.get("SOURCE_DATE_EPOCH")))
    os.environ["SOURCE_DATE_EPOCH"] = "0"
    OUT.mkdir(parents=True, exist_ok=True)
    # Cargo hashes rustflags into each crate identifier. Pass the checkout
    # path to rustc after that step to keep both identifiers and DWARF stable.
    os.environ["RUSTC_WRAPPER"] = str(WORK / "remap.sh")
    flags = ["--offline", "--locked", "--target", TARGET, "--release", "-Zbuild-std=core,alloc",
             *offline_sources()]
    if args.profile in BOARDS:
        write_wiring(args.profile, OUT)
        flags += ["--manifest-path", str(workspace() / "Cargo.toml"), "--target-dir", str(WORK / "target")]
    if CHIP == "esp32s3":
        # Limit duplication when LLVM inlines futures into the Xtensa executor.
        # The release image includes USB, BLE and both network services.
        flags += ["--config", 'profile.release.codegen-units=1',
                  "--config", 'target.xtensa-esp32s3-none-elf.rustflags=["-Cllvm-args=-inline-threshold=20"]']
    if args.profile != "default":
        flags += ["--features", args.profile + (",power-trace" if args.power_trace else "")]
    messages = subprocess.check_output([*CARGO, "build", *flags, "-p", "crust-board", "--lib",
                                        "--message-format=json-render-diagnostics"], text=True)
    keys, = (Path(m["out_dir"]) for m in map(json.loads, messages.splitlines())
             if m["reason"] == "build-script-executed" and "/xp-core/" in m["out_dir"])
    from guest import compile_guest
    profile = "device_control" if args.profile == "card_check" else args.profile
    # The oracle uses the recorded product version on screens and in requests.
    if profile in BOARDS:
        version = "2.1.0-crust.11"
    else:
        version = None if profile == "ui_oracle" else development_version(ROOT)
    if version:
        os.environ["CRUST_BUILD_VERSION"] = version
    else:
        os.environ.pop("CRUST_BUILD_VERSION", None)
    objects = compile_guest(keys, profile, PREFIX, ARCH, version)
    scripts = None
    if CHIP == "esp32s3":
        scripts, = (Path(m["out_dir"]) for m in map(json.loads, messages.splitlines())
                    if m["reason"] == "build-script-executed" and "/esp-bootloader-esp-idf/" in m["out_dir"])
    link(objects, WORK / "target" / args.profile, flags, scripts)


if __name__ == "__main__":
    main()
