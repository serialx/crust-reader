"""Compile the local 5.7.2 sources with the product's patches in Cargo scratch."""

from pathlib import Path
import runpy
import os
import shutil
import subprocess
import sys

OUT = Path(sys.argv[1]).resolve()
HERE = Path(__file__).resolve().parent
ROOT = Path(sys.argv[2]).resolve()
HOST = "--host" in sys.argv
OUT.mkdir(parents=True, exist_ok=True)
KIT = Path.home() / "pio-slots"
LIB = KIT / "crust-offline-kit/libdeps/default/Arduino-wolfSSL"
SRC = LIB / "src"
TARGET = os.getenv("TARGET")
XTENSA = TARGET == "xtensa-esp32s3-none-elf"
if XTENSA:
    PREFIX = str(KIT / "slot-hybrid/packages/toolchain-xtensa-esp-elf/bin/xtensa-esp32s3-elf-")
    CC = [PREFIX + "gcc", "-mlongcalls", "-mtext-section-literals"]
else:
    PREFIX = str(KIT / "slot-hybrid/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-")
    arch = "rv32imac" if TARGET == "riscv32imac-unknown-none-elf" else "rv32imc"
    CC = ["cc", "-DCRUST_TLS_HOST"] if HOST else [PREFIX + "gcc", "-march=" + arch + "_zicsr_zifencei", "-mabi=ilp32"]


class Patch:
    """Only the SCons calls used by patch_wolfssl.py, scoped to our build directory."""

    def subst(self, name):
        return {"$BUILD_DIR": OUT, "$PROJECT_DIR": OUT}[name]

    def AddBuildMiddleware(self, callback, pattern):
        assert pattern == "*internal.c"
        self.internal = callback(self, self)

    def srcnode(self):
        return self

    def get_abspath(self):
        return SRC / "src/internal.c"

    def File(self, path):
        return Path(path)


def library(name, sources, flags):
    objects = []
    for source in sources:
        obj = OUT / (source.name + ".o")
        subprocess.run([*CC, *flags, "-c", source, "-o", obj], check=True)
        objects.append(obj)
    archive = OUT / f"lib{name}.a"
    archive.unlink(missing_ok=True)
    subprocess.run(["ar" if HOST else PREFIX + "ar", "rcs", archive, *objects], check=True)


def build():
    archive = OUT / "libwolfssl.a"
    inputs = [HERE / "build.py", HERE / "port.h", HERE / "client.c", HERE / "pair.c", ROOT / "platformio.ini",
              ROOT / "scripts/patch_wolfssl.py", ROOT / "freeink-sdk/libs/network/SecureNet/src/SecureClient.cpp",
              LIB / "library.properties", *SRC.rglob("*.h"), *SRC.rglob("*.c")]
    if archive.exists() and all(p.stat().st_mtime_ns <= archive.stat().st_mtime_ns for p in inputs):
        return
    settings = OUT / ".pio/libdeps/default/Arduino-wolfSSL/src"
    settings.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(SRC / "user_settings.h", settings / "user_settings.h")
    sdk = OUT / "freeink-sdk"
    if not sdk.is_symlink():
        sdk.symlink_to(ROOT / "freeink-sdk")
    patch = Patch()
    runpy.run_path(str(ROOT / "scripts/patch_wolfssl.py"),
                   init_globals={"Import": lambda name: None, "env": patch})

    flags = ["-Os", "-ffunction-sections", "-fdata-sections", *(() if HOST or XTENSA else ("-msmall-data-limit=0",)),
             "-I", settings, "-I", SRC, "-include", HERE / "port.h"]
    if not HOST:
        flags.append(f"-fdebug-prefix-map={Path(PREFIX).parent.parent.resolve()}=/crust-toolchain")
    for line in (ROOT / "platformio.ini").read_text().splitlines():
        if line.strip().startswith(("-DWOLFSSL_", "-DNO_WOLFSSL_", "-DFREEINK_WOLFSSL_",
                                    "-DHAVE_", "-DWC_RC2", "-DFREEINK_NET_WOLFSSL",
                                    "-DFREEINK_CONTENT_WOLFSSL", "-DCONTENT_EXTERNAL_MINIZ")):
            # user_settings.h defines the same switch with an empty value
            # outside IDF. Match its spelling to avoid a redefinition warning.
            flag = line.strip()
            flags.append(flag + "=" if flag == "-DNO_WOLFSSL_ESP32_CRYPT_RSA_PRI" else flag)
    (OUT / "flags.txt").write_text("\n".join(map(str, CC + flags)) + "\n")
    # The C units that contribute code to the product map, including the
    # patched internal.c. Let the linker discard unused entry points.
    tls = "keys ssl tls tls13 wolfio"
    crypt = ("aes asn coding curve25519 des3 dh ecc fe_operations hash hmac kdf md5 "
             "memory pkcs12 pwdbased random rc2 rsa sha sha256 sp_c32 tfm wc_encrypt wc_port wolfmath")
    sources = [SRC / "src" / f"{unit}.c" for unit in tls.split()]
    sources += [SRC / "wolfcrypt/src" / f"{unit}.c" for unit in crypt.split()]
    library("wolfssl", [HERE / "client.c", HERE / "pair.c", patch.internal, *sources], flags)


if __name__ == "__main__":
    build()
