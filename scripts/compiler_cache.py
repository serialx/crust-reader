"""PlatformIO pre-build script: compile through ccache when it is available.

ccache on PATH is used automatically. CRUST_CCACHE names another binary, or
switches the cache off with 0. CI installs no ccache, so it compiles normally.
test/cmake/compiler_cache.cmake follows the same rule for the host tests.

ccache looks at the preprocessed source and all flags, so an object comes from
the cache only when the compiler would write the same bytes. Profiles do not
share objects: debug data names .pio/libdeps/<profile>, and the image stores
the hash of the ELF. scripts/check_cached_build.py compares a cached build with
a clean one.
"""

import hashlib
import os
from pathlib import Path
import shutil
import sys


# ccache adds this option for GCC, and GCC writes its options into the debug
# data. The ELF and the hash of it in the image would then change.
PREFIX = """#!/bin/sh
for argument; do
  shift
  [ "$argument" = -fdiagnostics-urls=always ] || set -- "$@" "$argument"
done
exec "$@"
"""


def find_ccache(environ=os.environ):
    choice = environ.get("CRUST_CCACHE", "")
    if choice == "0":
        return None
    found = shutil.which(choice or "ccache", path=environ.get("PATH"))
    if choice and found is None:
        raise RuntimeError(f"CRUST_CCACHE={choice}: no such program")
    return found and str(Path(found).resolve())


def write_program(path, text):
    if path.is_file() and path.read_text() == text:
        return
    temporary = path.with_name(f".{path.name}.{os.getpid()}")
    temporary.write_text(text)
    temporary.chmod(0o755)
    temporary.replace(path)


def write_launchers(directory, ccache, compilers, base):
    """Write a launcher per compiler, under the compiler's own name.

    Command lines stay as they are without a cache. SCons hashes the program
    it runs, so the launcher text carries the hash of the real compiler."""
    directory.mkdir(parents=True, exist_ok=True)
    prefix = directory / "ccache-prefix"
    write_program(prefix, PREFIX)
    for compiler in map(Path, compilers):
        digest = hashlib.sha256(compiler.read_bytes()).hexdigest()
        write_program(directory / compiler.name,
                      f"#!/bin/sh\n# compiler sha256 {digest}\n"
                      f"export CCACHE_BASEDIR='{base}' CCACHE_COMPILERCHECK=content CCACHE_PREFIX='{prefix}'\n"
                      f"exec '{ccache}' '{compiler}' \"$@\"\n")


def enable(env):
    ccache = None if env.IsIntegrationDump() else find_ccache()
    if not ccache:
        return
    mcu = env.BoardConfig().get("build.mcu")
    xtensa = mcu in ("esp32", "esp32s2", "esp32s3")
    package = "toolchain-xtensa-esp-elf" if xtensa else "toolchain-riscv32-esp"
    prefix = f"xtensa-{mcu}-elf" if xtensa else "riscv32-esp-elf"
    binaries = Path(env.PioPlatform().get_package_dir(package)) / "bin"
    project = Path(env.subst("$PROJECT_DIR"))
    launchers = project / ".pio/compiler-cache" / prefix
    write_launchers(launchers, ccache, [binaries / f"{prefix}-{name}" for name in ("gcc", "g++")], project)
    env.PrependENVPath("PATH", str(launchers))
    print(f"Compiler cache: {ccache}")


if "Import" in globals():
    Import("env")  # noqa: F821 -- provided by PlatformIO
    try:
        enable(globals()["env"])
    except (OSError, RuntimeError) as error:
        sys.exit(f"Compiler cache: {error}")
