#!/usr/bin/env python3
"""Check distinct CI board targets and features with the local PlatformIO Python.

Run at the project root with the board packages, SDK, compilers and Rust
toolchains already installed. No PlatformIO builds, installs or local INI.
"""
import argparse
import json
import os
from pathlib import Path
import re
import runpy
import shlex
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PANEL = ROOT / "freeink-sdk/libs/hardware/BoardConfig/include/PanelDrivers.h"


def validate_devices(profile, defines, header):
    # The preprocessor otherwise silently treats a misspelled device as false.
    known = set(re.findall(r"\bFREEINK_DEVICE_\w+", header))
    names = {d if isinstance(d, str) else d[0] for d in defines}
    devices = {d for d in names if d.startswith("FREEINK_DEVICE_")}
    if not devices or devices - known:
        raise ValueError(f"{profile}: unknown board define {sorted(devices - known) or 'missing FREEINK_DEVICE_*'}")


def environment(config, profile, mcu):
    from SCons.Environment import Environment

    section = "env:" + profile
    board = config.get(section, "board") + ".json"
    paths = (Path(config.get("platformio", "boards_dir")),
             Path(config.get("platformio", "platforms_dir")) / "espressif32/boards")
    manifest = next((folder / board for folder in paths if (folder / board).is_file()), None)
    if not manifest:
        raise ValueError(f"{profile}: missing board manifest {board}")
    build = json.loads(manifest.read_text())["build"]
    if build["mcu"] != mcu:
        raise ValueError(f"{profile}: matrix MCU {mcu} disagrees with {board}")

    class Dump(Environment):
        """Supply the PlatformIO queries of build_rust.py without running a build."""

        def IsIntegrationDump(self):
            return True

        def BoardConfig(self):
            return {"build." + k: v for k, v in build.items()}

        def GetProjectOption(self, key, default=None):
            return config.get(section, key, default)

        def PioPlatform(self):
            return self

        def get_package_dir(self, package):
            return Path(config.get("platformio", "packages_dir")) / package

        def AddBuildMiddleware(self, *args):
            pass  # No C++ objects to attach dependencies to.

        def Exit(self, status):
            raise ValueError(f"{profile}: build hook failed ({status})")

    env = Dump(tools=[], PROJECT_DIR=str(ROOT), BUILD_DIR=str(ROOT / ".pio/build" / profile),
               PYTHONEXE=sys.executable, PIOENV=profile, BUILD_FLAGS=config.get(section, "build_flags"))
    validate_devices(profile, env.ParseFlags(env["BUILD_FLAGS"])["CPPDEFINES"], PANEL.read_text())
    return env


def commands():
    import yaml
    from platformio.project.config import ProjectConfig

    config = ProjectConfig(str(ROOT / "platformio.ini"), parse_extra=False)
    packages = Path(config.get("platformio", "packages_dir"))
    scons = sorted(packages.glob("tool-scons/scons-local-*"))
    if len(scons) != 1:
        raise ValueError(f"Expected one local SCons under {packages}/tool-scons")
    sys.path.insert(0, str(scons[0]))
    workflow = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text())
    profiles = workflow["jobs"]["build"]["strategy"]["matrix"]["include"]
    if not profiles:
        raise ValueError("Empty CI build matrix")
    groups = {}
    for row in profiles:
        profile = row["env"]
        env = environment(config, profile, row["mcu"])
        # The hook queries the SDK with the target compiler, then skips Cargo
        # and archive processing in integration dump mode.
        values = runpy.run_path(str(ROOT / "scripts/build_rust.py"),
                                init_globals={"Import": lambda name: None, "env": env})
        cargo = values["command"]
        target = cargo[cargo.index("--target") + 1]
        features = cargo[cargo.index("--features") + 1].split(",")
        if not any(f.startswith("display-") for f in features):
            raise ValueError(f"{profile}: no display selected")
        key = target, tuple(sorted(set(features)))
        if key not in groups:
            command = ["cargo", *cargo[1:cargo.index("build")], "check", "--locked", "--offline",
                       "--release", "-p", "xp-ffi", "--target", target, "--features", ",".join(features),
                       "-Zbuild-std=core,alloc"]
            groups[key] = ([], command)
        groups[key][0].append(profile)
    return groups.values()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--print", action="store_true", help="show commands without running Cargo")
    args = parser.parse_args()
    os.chdir(ROOT)
    os.environ.update(RUSTUP_AUTO_INSTALL="0", CARGO_NET_OFFLINE="true", RUSTC_BOOTSTRAP="1")
    failed = []
    try:
        print("# Run in rust/", flush=True)
        for profiles, command in commands():
            label = ", ".join(profiles)
            print(f"# {label}\nRUSTC_BOOTSTRAP=1 {shlex.join(command)}", flush=True)
            if not args.print and subprocess.run(command, cwd=ROOT / "rust").returncode:
                failed.append(label)
    except (KeyError, OSError, ValueError, ImportError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    if failed:
        print("Failed profiles:", ", ".join(failed), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
