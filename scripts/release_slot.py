#!/usr/bin/env python3
"""Build a committed gh_release tip at this Mac's fixed cache path."""
import argparse
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

import cost
import firmware_size
from link_map import checked_map

ROOT = Path(__file__).resolve().parents[1]
SLOT = Path.home() / "orca/workspaces/crust-reader/release-slot"
LOCK = Path("/tmp/crust/heavy.lock1")
DEFAULT_CORE = Path.home() / ".platformio"
CORE = Path(os.environ.get("CRUST_RELEASE_CORE", DEFAULT_CORE))
PACKAGES = CORE / "packages"
PREFIX = str(PACKAGES / "toolchain-riscv32-esp/bin/riscv32-esp-elf-")
PROFILE = ".pio/build/gh_release"
COMMAND = ["pio", "run", "--disable-auto-clean", "-e", "gh_release", "-j", "6"]


def git(root, *args):
    return subprocess.check_output(["git", "-C", root, *args], text=True).rstrip("\n")


def physical(path):
    if path.resolve() != path:
        raise ValueError(f"expected physical path without symlinks: {path}")
    return path


def clean(root):
    if Path(git(root, "rev-parse", "--show-toplevel")) != root:
        raise ValueError(f"wrong worktree root: {root}")
    if git(root, "status", "--porcelain", "--ignore-submodules=none", "-uall"):
        raise ValueError(f"dirty tree: {root}")


def verify(root, commit, sdk):
    if git(root, "rev-parse", "HEAD") != commit or git(root, "branch", "--show-current"):
        raise ValueError("expected the requested detached commit in the slot")
    if os.path.lexists(root / "platformio.local.ini"):
        raise ValueError("remove platformio.local.ini from the slot")
    module = physical(root / "freeink-sdk")
    if git(module, "rev-parse", "HEAD") != sdk:
        raise ValueError(f"wrong freeink-sdk, expected {sdk}")
    clean(module)
    clean(root)
    if git(module, "ls-files", "--others", "--ignored", "--exclude-standard"):
        raise ValueError("unexpected ignored files in the slot SDK")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def package():
    """Pin the installed C3 package on first use. Never rebuild it in the slot."""
    platform = physical(CORE / "platforms/espressif32/platform.json")
    versions = {"espressif32": json.loads(platform.read_bytes())["version"]}
    for name in ("framework-arduinoespressif32", "framework-arduinoespressif32-libs",
                 "toolchain-riscv32-esp"):
        info = json.loads(physical(PACKAGES / name / "package.json").read_bytes())
        if info["name"] != name:
            raise ValueError(f"unexpected package {name}")
        versions[name] = info["version"]
    chip = physical(PACKAGES / "framework-arduinoespressif32-libs/esp32c3")
    request = chip / "sdkconfig.crosspoint"
    if (versions["espressif32"] != "55.03.311" or not (chip / "sdkconfig.orig").is_file()
            or b"/./managed_components/" in (chip / "lib/libespressif__mdns.a").read_bytes()
            or sha(request) != "5ace3607de5a536939ae983bef1ccaee11448bbc929a29b072288ec02e551af8"):
        raise ValueError("expected the prepared C3 framework of the J5A release profile")
    files = [platform, chip / "sdkconfig", request, Path(PREFIX + "gcc"), Path(PREFIX + "g++"),
             *sorted((chip / "lib").glob("*.a"))]
    digest = hashlib.sha256()
    for path in files:
        digest.update(f"{physical(path)} {sha(path)}\n".encode())
    return dict(versions=versions, digest=digest.hexdigest())


def generated(root):
    """Only accept the normal pre-build outputs outside .pio."""
    files = {}
    ignored = git(root, "ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", ":!.pio/**")
    for name in filter(None, ignored.split("\0")):
        if name.startswith(".pio/"):  # nested Git dependencies
            continue
        if not re.fullmatch(r"src/.+\.generated\.h|sdkconfig\.defaults|"
                            r"lib/I18n/(I18nKeys\.h|I18nStrings\.(cpp|h)|i18n_generated\.rs)", name):
            raise ValueError(f"unexpected ignored input: {name}")
        files[name] = sha(physical(root / name))
    return files


def prepare(owner, slot, commit, sdk, packages):
    physical(slot)
    if not slot.exists():
        git(owner, "worktree", "add", "--detach", str(slot), commit)
        git(slot, "-c", "protocol.file.allow=always", "-c", f"submodule.freeink-sdk.url={owner}/freeink-sdk",
            "submodule", "update", "--init", "--checkout", "freeink-sdk")
        verify(slot, commit, sdk)
        record = Path(git(slot, "rev-parse", "--absolute-git-dir")) / "release-slot.json"
        record.write_text(json.dumps(dict(root=str(slot), package=packages, generated={})))
    common = ("rev-parse", "--path-format=absolute", "--git-common-dir")
    if git(slot, *common) != git(owner, *common) or not (slot / ".git").is_file():
        raise ValueError("slot must be a linked worktree of this repository")
    record = Path(git(slot, "rev-parse", "--absolute-git-dir")) / "release-slot.json"
    state = json.loads(record.read_bytes())
    if state["root"] != str(slot) or state["package"] != packages:
        raise ValueError("release slot path or installed package changed")
    verify(slot, git(slot, "rev-parse", "HEAD"), sdk)
    physical(slot / ".pio")
    outputs = generated(slot)
    if outputs != state["generated"]:
        raise ValueError("stale generated input in the slot")
    # Only the private worktree's own outputs may be discarded. Never git clean.
    directories = [physical(slot / name) for name in
                   (PROFILE, ".pio/libdeps/gh_release", ".pio/compiler-cache", ".pio/release-scons")]
    if git(slot, "ls-files", "--", ".pio") or git(slot, "ls-tree", commit, "--", ".pio"):
        raise ValueError("tracked files under .pio")
    for name in outputs:
        (slot / name).unlink()
    state["generated"] = {}
    record.write_text(json.dumps(state))
    for path in directories:
        if path.exists():
            shutil.rmtree(path)
    git(slot, "checkout", "--detach", "--no-overwrite-ignore", commit)
    verify(slot, commit, sdk)
    if generated(slot):
        raise ValueError("unexpected generated input after checkout")
    return record


def validate_core():
    if CORE == DEFAULT_CORE:
        return
    for tool in (Path(PREFIX + "gcc"), Path(PREFIX + "g++"), CORE / "penv/bin/pio"):
        if not tool.is_file() or not os.access(tool, os.X_OK):
            raise ValueError(f"CRUST_RELEASE_CORE lacks the installed C3 toolchain or PlatformIO: {tool}")


@contextmanager
def core_lock():
    if CORE == DEFAULT_CORE:
        yield
        return
    with physical(CORE).with_name(CORE.name + ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


@contextmanager
def heavy_lock():
    with LOCK.open("a") as lock:
        while True:
            fcntl.flock(lock, fcntl.LOCK_EX)
            swap = subprocess.check_output(["sysctl", "vm.swapusage"], text=True)
            used = re.search(r"used\s*=\s*([\d.]+)M", swap)
            if not used:
                raise ValueError("cannot measure Mac swap usage")
            if float(used[1]) <= 1500:
                break
            fcntl.flock(lock, fcntl.LOCK_UN)
            time.sleep(15)
        yield


def build_environment(out):
    # Do not inherit another checkout's PIO, compiler, cache or clock overrides.
    # Git can use the user's SSH agent to fetch the pinned JPEGDEC revision.
    inherit = ("HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL", "SSH_AUTH_SOCK")
    env = {k: os.environ[k] for k in inherit if k in os.environ}
    env.update(PATH=f"/tmp/crust/keep/ccache/bin:{CORE}/penv/bin:{os.environ['PATH']}",
               PWD=str(SLOT), CRUST_CHECK_BUILD="1", CARGO_BUILD_JOBS="3", PYTHONDONTWRITEBYTECODE="1",
               CCACHE_STATSLOG=str(out / "ccache.stats"), PLATFORMIO_BUILD_CACHE_DIR=str(SLOT / ".pio/release-scons"))
    if CORE != DEFAULT_CORE:
        env["PLATFORMIO_CORE_DIR"] = str(CORE)
    if not shutil.which("ccache", path=env["PATH"]):
        raise ValueError("ccache required")
    return env


def build(out, env):
    entry = dict(argv=COMMAND)
    start = time.monotonic()
    with (out / "build.log").open("x") as log:
        status = cost.execute(COMMAND, entry=entry, env=env, cwd=SLOT, stdout=log, stderr=subprocess.STDOUT,
                              capture=True)
    entry["seconds"] = round(time.monotonic() - start, 6)
    cost.append(out / "cost.jsonl", entry)
    if status or not (entry["ccache_hits"] + entry["ccache_misses"]):
        raise ValueError(f"release build failed or bypassed ccache, see {out}/build.log")
    return entry


def save(out, commit, sdk, packages, rustc, entry):
    image = SLOT / PROFILE
    elf, binary = image / "firmware.elf", image / "firmware.bin"
    checked_map(elf, prefix=PREFIX)
    firmware_size.verify_image(binary, elf.read_bytes())
    if binary.read_bytes()[176:208].hex() != sha(elf):
        raise ValueError("expected a whole-ELF release digest")
    _, ram = firmware_size.sections(PREFIX, elf)
    if len(ram) != 3:
        raise ValueError("incomplete static RAM sections")
    hashes = {}
    for name in ("firmware.bin", "firmware.elf", "firmware.map"):
        hashes[name] = sha(image / name)
        shutil.copyfile(image / name, out / name)
        if sha(out / name) != hashes[name]:
            raise ValueError(f"copy differs: {name}")
    size, static = binary.stat().st_size, sum(ram.values())
    manifest = dict(commit=commit, sdk=sdk, root=str(SLOT), core=str(CORE), package=packages, rustc=rustc, cost=entry,
                    image_bytes=size, static_ram=static, sha256=hashes)
    (out / "SHA256SUMS").write_text("".join(f"{digest}  {name}\n" for name, digest in hashes.items()))
    (out / "MANIFEST.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"{commit} gh_release {size} B, static RAM {static} B, "
          f"{entry['ccache_hits']} hits {entry['ccache_misses']} misses, "
          f"{entry['seconds']:.2f} wall s {entry['cpu_seconds']:.2f} CPU s, {out}")


def run(revision, out):
    validate_core()
    if any(key in os.environ for key in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR")):
        raise ValueError("unset Git directory overrides")
    clean(ROOT)
    commit = git(ROOT, "rev-parse", "--verify", "--end-of-options", revision + "^{commit}")
    sdk = git(ROOT, "rev-parse", commit + ":freeink-sdk")
    if git(ROOT / "freeink-sdk", "rev-parse", "HEAD") != sdk:
        raise ValueError(f"caller needs pinned SDK {sdk}")
    if out.exists() or out.is_relative_to(SLOT) or out.is_relative_to(ROOT):
        raise ValueError("use a new output directory outside both worktrees")
    print(f"Waiting for {LOCK} to build {commit}", flush=True)
    # The fixed heavy lock also serializes access to the one release worktree.
    with core_lock(), heavy_lock():
        clean(ROOT)
        packages = package()
        record = prepare(ROOT, SLOT, commit, sdk, packages)
        out.mkdir(parents=True)
        try:
            env = build_environment(out)
            rustc = subprocess.check_output(["rustc", "--version"], cwd=SLOT / "rust",
                                            env=dict(env, RUSTUP_AUTO_INSTALL="0"), text=True).strip()
            entry = build(out, env)
        finally:
            verify(SLOT, commit, sdk)
            state = json.loads(record.read_bytes())
            state["generated"] = generated(SLOT)
            record.write_text(json.dumps(state))
        if package() != packages:
            raise ValueError("installed package changed during the build")
        save(out, commit, sdk, packages, rustc, entry)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("commit")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    try:
        run(args.commit, args.out.resolve())
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"release slot: {error}")


if __name__ == "__main__":
    main()
