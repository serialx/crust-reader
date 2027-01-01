#!/usr/bin/env python3
"""Offline C3 application build. Never writes a board or a product build tree."""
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

WORK = Path(__file__).resolve().parent
ROOT = WORK.parent
HERE = WORK / "board"
SLOTS = Path.home() / "pio-slots"
TOOLS = SLOTS / "slot-hybrid"
PREFIX = str(TOOLS / "packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-")
OUT = WORK / "target/native"
ARCH = ["-march=rv32imc_zicsr_zifencei", "-mabi=ilp32"]
TARGET = "riscv32imc-unknown-none-elf"
CARGO = ["rustup", "run", "1.101.0", "cargo"]
sys.path[:0] = [str(ROOT / "rust/crates/crust-sim"), str(ROOT / "scripts")]


def offline_sources():
    # Cargo replaces the registry as a whole. Combine the cached
    # dependencies with rust-src's own vendored sysroot dependencies.
    sysroot = subprocess.check_output(["rustup", "run", "1.101.0", "rustc", "--print", "sysroot"], text=True).strip()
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
    # esp-wifi-sys needs its own printf archive for radio logging. Its %g
    # keeps trailing zeroes and changes JSON on the card and over HTTP.
    # Resolve the guest's formatters to newlib as on the product.
    formatters = ("snprintf", "vsnprintf", "sprintf", "vsprintf")
    args = [*objects, "--wrap=__atomic_compare_exchange_1", *("--wrap=" + f for f in formatters),
            "-Tlinkall.x", "-T" + str(HERE / "runtime.x"),
            "-Map=" + str(image / "firmware.map"), "--error-limit=0", "--no-demangle"]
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
    subprocess.run([*CARGO, "rustc", *flags, "-p", "crust-board", "--bin", "crust-board", "--",
                    "-C", f"linker={HERE / 'order.py'}", "-C", "linker-flavor=ld.lld"], check=True)
    elf = image / "firmware.elf"
    shutil.copyfile(WORK / "target" / TARGET / "release/crust-board", elf)
    subprocess.run([TOOLS / "penv/bin/python3", TOOLS / "packages/tool-esptoolpy/esptool.py",
                    "--chip", "esp32c3", "elf2image", "--use-segments", "--elf-sha256-offset", "0xb0",
                    "--flash-mode", "dio", "--flash-size", "16MB",
                    "--flash-freq", "80m", "-o", image / "firmware.bin", elf], check=True)
    for name in ["bootloader.bin", "partitions.bin"]:
        shutil.copyfile(Path("/tmp/crust/keep/base-join81/default") / name, image / name)
    if (image / "firmware.bin").stat().st_size > 6553600:
        raise SystemExit("image exceeds application slot")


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
    parser.add_argument("profile", choices=["client_probe", "client_loopback", "default", "device_control", "ui_oracle", "card_check", "ble_scan"], nargs="?", default="default")
    parser.add_argument("--power-trace", action="store_true", help="Count idle wakes in a test image")
    parser.add_argument("--release", action="store_true", help="stamp new files with 1 January of this build year")
    args = parser.parse_args()
    if args.power_trace and args.profile == "default":
        parser.error("--power-trace needs a test profile")
    os.chdir(WORK)
    # esp-bootloader-esp-idf embeds the wall clock in the app descriptor
    # unless the builder supplies a reproducible timestamp.
    os.environ.setdefault("SOURCE_DATE_EPOCH", "0")
    os.environ.update(CARGO_HOME=str(SLOTS / "slot-embassy/cargo"), PYTHON=sys.executable,
                      CARGO_BUILD_JOBS="3", RUSTC_BOOTSTRAP="1", PYTHONDONTWRITEBYTECODE="1")
    # Match scripts/git_branch.py. esp_app_desc includes a UTC timestamp.
    os.environ["CRUST_CARD_YEAR"] = str(card_year(args.release, os.environ.get("SOURCE_DATE_EPOCH")))
    os.environ["SOURCE_DATE_EPOCH"] = "0"
    OUT.mkdir(parents=True, exist_ok=True)
    # Cargo hashes rustflags into each crate identifier. Pass the checkout
    # path to rustc after that step to keep both identifiers and DWARF stable.
    os.environ["RUSTC_WRAPPER"] = str(WORK / "remap.sh")
    flags = ["--offline", "--locked", "--target", TARGET, "--release", "-Zbuild-std=core,alloc",
             *offline_sources()]
    if args.profile != "default":
        flags += ["--features", args.profile + (",power-trace" if args.power_trace else "")]
    messages = subprocess.check_output([*CARGO, "build", *flags, "-p", "crust-board", "--lib",
                                        "--message-format=json-render-diagnostics"], text=True)
    keys, = (Path(m["out_dir"]) for m in map(json.loads, messages.splitlines())
             if m["reason"] == "build-script-executed" and "/xp-core/" in m["out_dir"])
    from guest import compile_guest
    profile = "device_control" if args.profile == "card_check" else args.profile
    # The oracle uses the recorded product version on screens and in requests.
    version = None if profile == "ui_oracle" else development_version(ROOT)
    if version:
        os.environ["CRUST_BUILD_VERSION"] = version
    else:
        os.environ.pop("CRUST_BUILD_VERSION", None)
    objects = compile_guest(keys, profile, PREFIX, ARCH, version)
    link(objects, WORK / "target" / args.profile, flags)


if __name__ == "__main__":
    main()
