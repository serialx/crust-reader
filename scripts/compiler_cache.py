"""PlatformIO pre-build script: compile through ccache when it is available.

ccache on PATH is used automatically. CRUST_CCACHE names another binary, or
switches the cache off with 0. Shared C3 checks require ccache on PATH or
the cache switched off. CI installs no ccache, so it compiles normally.
The host tests follow the same rule in their own compiler_cache.cmake.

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


def shared_c3_inputs(env, local):
    """Only ordinary C3 check compiles on already provisioned, stable slots."""
    if (sys.platform != "darwin" or env.BoardConfig().get("build.mcu") != "esp32c3"
            or env["PIOENV"] not in ("default", "ui_oracle") or os.getenv("CRUST_CHECK_BUILD") != "1"):
        return None
    slots = Path.home() / "pio-slots"
    if local not in (slots / f"slot-{n}" / "packages" for n in range(1, 5)):
        return None
    peer = slots / "slot-4" / "packages"
    if not peer.is_dir():
        return None
    # The peer needs the same two mapping options for a common cache key,
    # even though its compiler and framework happen to share one root.
    if local == peer:
        return peer
    chip = "framework-arduinoespressif32-libs/esp32c3/"
    files = (chip + "sdkconfig.crosspoint", chip + "sdkconfig.orig",
             "toolchain-riscv32-esp/bin/riscv32-esp-elf-gcc", "toolchain-riscv32-esp/bin/riscv32-esp-elf-g++")
    trees = ("framework-arduinoespressif32", chip + "include", chip + "flags",
             chip + "dio_qspi/include", chip + "qio_qspi/include")

    def identity(root):
        result = {}
        for name in files:
            result[name] = hashlib.sha256((root / name).read_bytes()).digest()
        for tree in trees:
            if not (root / tree).is_dir():
                raise OSError(f"missing {tree}")
            for path in (root / tree).rglob("*"):
                if path.is_file() and path.suffix != ".pyc":
                    result[path.relative_to(root)] = hashlib.sha256(path.read_bytes()).digest()
        return result

    try:
        if identity(local) == identity(peer):
            return peer
    except OSError as error:
        print(f"Private C3 inputs: {error}")
    return None


def write_launchers(directory, ccache, compilers, base, shared=None):
    """Write a launcher per compiler, under the compiler's own name.

    Command lines stay as they are without a cache. SCons hashes the program
    it runs, so the launcher text carries the hash of the real compiler."""
    directory.mkdir(parents=True, exist_ok=True)
    prefix = directory / "ccache-prefix"
    write_program(prefix, PREFIX)
    for compiler in map(Path, compilers):
        digest = hashlib.sha256(compiler.read_bytes()).hexdigest()
        command = f"exec '{ccache}' '{compiler}' \"$@\"\n"
        shell = "/bin/sh"
        if shared:
            # Redirect only the verified framework inputs. Keep the map for
            # GCC's implicit headers under its own package root and add a
            # second map for the shared framework. Linking stays local.
            shell = "/bin/bash"
            local = compiler.parents[2]
            command = (
                f"src='{local}'\ndst='{shared}'\n"
                'case " $* " in\n'
                '  *" -c "*"-ffile-prefix-map=$src=/packages"*|*"-ffile-prefix-map=$src=/packages"*" -c "*)\n'
                # Old entries can contain absolute toolchain paths on either slot.
                '    export CCACHE_NAMESPACE="${CCACHE_NAMESPACE:+$CCACHE_NAMESPACE:}crust-package-maps-v2"\n'
                '    from="$src/framework-arduinoespressif32"\n'
                '    to="$dst/framework-arduinoespressif32"\n'
                '    set -- "${@//$from/$to}" "-ffile-prefix-map=$dst=/packages" ;;\n'
                "esac\n" + command
            )
        write_program(directory / compiler.name,
                      f"#!{shell}\n# compiler sha256 {digest}\n"
                      f"export CCACHE_BASEDIR='{base}' CCACHE_COMPILERCHECK=content CCACHE_PREFIX='{prefix}'\n"
                      + command)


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
    shared = shared_c3_inputs(env, binaries.parent.parent)
    # A wrapper can rewrite the package maps after we select the shared cache key.
    if shared and os.getenv("CRUST_CCACHE"):
        raise RuntimeError("Unset CRUST_CCACHE for shared C3 checks. Put ccache on PATH or set CRUST_CCACHE=0.")
    write_launchers(launchers, ccache, [binaries / f"{prefix}-{name}" for name in ("gcc", "g++")], project, shared)
    env.PrependENVPath("PATH", str(launchers))
    print(f"Compiler cache: {ccache}")


if "Import" in globals():
    Import("env")  # noqa: F821 -- provided by PlatformIO
    try:
        enable(globals()["env"])
    except (OSError, RuntimeError) as error:
        sys.exit(f"Compiler cache: {error}")
