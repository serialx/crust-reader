"""Plugin credential differential on the shipping request path.

Builds the xp-ffi archive with the shipping features plus the host-only
`plugin-credential-oracle` entry, links it with the shipping
XP_PLUGIN_PHYSICAL leaves (src/activities/plugins/PluginPhysical.cpp) and
src/util/PluginHttpIo.cpp, and runs driver.cpp. The native side is the kept
activity reference, copied by native.py. The output names cases and hashes
only, never request material."""
import argparse
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE))
import native  # noqa: E402
sys.path.insert(0, str(ROOT / "test/plugin_policy"))
from http_helpers import helpers  # noqa: E402

p = argparse.ArgumentParser()
p.add_argument("--build", type=Path, required=True)
p.add_argument("--json-include", type=Path, required=True)
p.add_argument("--archive", type=Path, help="prebuilt archive with the plugin-credential-oracle feature")
a = p.parse_args()
a.build.mkdir(parents=True, exist_ok=True)
if not (a.json_include / "ArduinoJson.h").is_file():
    p.error(f"--json-include {a.json_include} has no ArduinoJson.h")

archive = a.archive
if not archive:
    target = a.build / "target"
    subprocess.run(["cargo", "build", "--offline", "--locked", "--release", "-p", "xp-ffi", "--target-dir",
                    str(target), "--features", "chapter-test,sd-font-catalog,plugin-credential-oracle"],
                   cwd=ROOT / "rust", check=True, env={**os.environ, "RUSTC_BOOTSTRAP": "1"})
    archive = target / "release/libxp_ffi.a"

# The token read the native side makes: HalStorage::readBoundedFile, unchanged.
hal = (ROOT / "lib/hal/HalStorage.cpp").read_text()
read = native.body(hal, "bool HalStorage::readBoundedFile(")
(a.build / "ShippingStorage.inc").write_text(read.replace("HalStorage::readBoundedFile", "readBoundedFile"))
native.generate(a.build / "native.cpp")

include = [HERE / "stubs", ROOT / "test/plugin_policy/stubs", a.build, ROOT / "src", ROOT / "rust/crates/xp-ffi/include",
           a.json_include, ROOT / "lib/HttpHeader", ROOT / "lib/Utf8", ROOT]
sources = [helpers(a.build), HERE / "driver.cpp", a.build / "native.cpp", ROOT / "src/activities/plugins/PluginPhysical.cpp",
           *(ROOT / f"src/util/{name}.cpp" for name in ("PluginHttpIo", "PluginEventIo", "UrlUtils",
                                                          "StringUtils")),
           ROOT / "lib/Utf8/Utf8.cpp",
           ROOT / "test/plugin_policy/HttpGuardLeaves.cpp", ROOT / "test/cmake/xp_ffi_host.cpp"]
# Unused functions in the shipping objects reference leaves outside this test.
prune = "-Wl,-dead_strip" if sys.platform == "darwin" else "-Wl,--gc-sections"
objects = []
compile_cxx = [sys.executable, ROOT / "test/host_cxx.py", "c++"]
for source in sources:
    obj = a.build / (source.stem + ".o")
    subprocess.run([*compile_cxx, "-std=c++20", "-DXP_SD_FONT_CATALOG", "-DCROSSPOINT_VERSION=\"1.0.0\"", "-O1", "-g",
                    "-ffunction-sections", "-fdata-sections",
                    "-include", str(HERE / "stubs/HalStorage.h"), *(f"-I{d}" for d in include),
                    "-c", str(source), "-o", str(obj)], check=True)
    objects.append(obj)
md5 = a.build / "md5.o"
subprocess.run([*compile_cxx, "-x", "c++", "-c", str(ROOT / "freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c"),
                "-o", str(md5)], check=True)
binary = a.build / "credentials"
subprocess.run(["c++", *map(str, objects), str(md5), str(archive), prune, "-o", str(binary)], check=True)
sys.exit(subprocess.run([str(binary)]).returncode)
