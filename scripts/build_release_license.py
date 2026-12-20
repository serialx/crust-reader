#!/usr/bin/env python3
"""Collect source references and original notices for a firmware release."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys


PROJECT_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(PROJECT_DIR / "scripts"))
from branding import PRODUCT_NAME, REPOSITORY_URL  # noqa: E402

LIBRARY_NOTICES = {
    "Arduino-wolfSSL": ("LICENSING", "COPYING"),
    "JPEGDEC": ("LICENSE",),
    "NimBLE-Arduino": ("LICENSE", "NOTICE"),
    "SdFat": ("LICENSE.md",),
}
VENDORED_LIB_NOTICES = {
    "EpdFont": ("licenses/borrowed-code.txt", "licenses/fonts.txt"),
    "Epub": ("licenses/borrowed-code.txt", "licenses/hyphenation.txt"),
    "MiniBidi": ("licenses/borrowed-code.txt",),
    "OtShaper": ("licenses/borrowed-code.txt",),
    "QRCode": ("lib/QRCode/LICENSE.txt",),
    "expat": ("lib/expat/ExpatErrors.cpp", "lib/expat/expat.h", "lib/expat/expat_external.h"),
    "miniz": ("lib/miniz/third_party/miniz.h",),
}
# These files carry their notices in C comments and are read by the comment scanner.
SOURCE_COMMENT_NOTICES = frozenset({"expat", "miniz"})
RUST_CRATE_NOTICES = {
    ("atomic-polyfill", "1.0.3"): ("licenses/rust/atomic-polyfill-1.0.3", ("LICENSE-MIT",)),
    ("base64", "0.13.1"): ("licenses/rust/base64-0.13.1", ("LICENSE-MIT",)),
    ("block-buffer", "0.10.4"): ("licenses/rust/block-buffer-0.10.4", ("LICENSE-MIT",)),
    ("byteorder", "1.5.1"): ("licenses/rust/byteorder-1.5.1", ("LICENSE-MIT",)),
    ("cfg-if", "1.0.5"): ("licenses/rust/cfg-if-1.0.5", ("LICENSE-MIT",)),
    ("cpufeatures", "0.2.17"): ("licenses/rust/cpufeatures-0.2.17", ("LICENSE-MIT",)),
    ("critical-section", "1.2.0"): ("licenses/rust/critical-section-1.2.0", ("LICENSE-MIT",)),
    ("crypto-common", "0.1.7"): ("licenses/rust/crypto-common-0.1.7", ("LICENSE-MIT",)),
    ("digest", "0.10.7"): ("licenses/rust/digest-0.10.7", ("LICENSE-MIT",)),
    ("embedded-websocket", "0.9.5"): ("licenses/rust/embedded-websocket-0.9.5", ("LICENSE-MIT",)),
    ("futures", "0.3.34"): ("licenses/rust/futures-0.3.34", ("LICENSE-MIT",)),
    ("futures-channel", "0.3.34"): ("licenses/rust/futures-channel-0.3.34", ("LICENSE-MIT",)),
    ("futures-core", "0.3.34"): ("licenses/rust/futures-core-0.3.34", ("LICENSE-MIT",)),
    ("futures-io", "0.3.34"): ("licenses/rust/futures-io-0.3.34", ("LICENSE-MIT",)),
    ("futures-sink", "0.3.34"): ("licenses/rust/futures-sink-0.3.34", ("LICENSE-MIT",)),
    ("futures-task", "0.3.34"): ("licenses/rust/futures-task-0.3.34", ("LICENSE-MIT",)),
    ("futures-util", "0.3.34"): ("licenses/rust/futures-util-0.3.34", ("LICENSE-MIT",)),
    ("generic-array", "0.14.7"): ("licenses/rust/generic-array-0.14.7", ("LICENSE",)),
    ("hash32", "0.2.1"): ("licenses/rust/hash32-0.2.1", ("LICENSE-MIT",)),
    ("heapless", "0.7.17"): ("licenses/rust/heapless-0.7.17", ("LICENSE-MIT",)),
    ("httparse", "1.10.1"): ("licenses/rust/httparse-1.10.1", ("LICENSE-MIT",)),
    ("libc", "0.2.192"): ("licenses/rust/libc-0.2.192", ("LICENSE-MIT",)),
    ("lock_api", "0.4.14"): ("licenses/rust/lock_api-0.4.14", ("LICENSE-MIT",)),
    ("pin-project-lite", "0.2.19"): ("licenses/rust/pin-project-lite-0.2.19", ("LICENSE-MIT",)),
    ("rand_core", "0.6.4"): ("licenses/rust/rand_core-0.6.4", ("LICENSE-MIT",)),
    ("rustc_version", "0.4.1"): ("licenses/rust/rustc_version-0.4.1", ("LICENSE-MIT",)),
    ("scopeguard", "1.2.0"): ("licenses/rust/scopeguard-1.2.0", ("LICENSE-MIT",)),
    ("semver", "1.0.28"): ("licenses/rust/semver-1.0.28", ("LICENSE-MIT",)),
    ("sha1", "0.10.7"): ("licenses/rust/sha1-0.10.7", ("LICENSE-MIT",)),
    ("spin", "0.9.9"): ("licenses/rust/spin-0.9.9", ("LICENSE",)),
    ("stable_deref_trait", "1.2.1"): ("licenses/rust/stable_deref_trait-1.2.1", ("LICENSE-MIT",)),
    ("typenum", "1.20.1"): ("licenses/rust/typenum-1.20.1", ("LICENSE-MIT",)),
    ("version_check", "0.9.5"): ("licenses/rust/version_check-0.9.5", ("LICENSE-MIT",)),
    ("adler2", "2.0.1"): ("licenses/rust/adler2-2.0.1", ("LICENSE-0BSD", "LICENSE-APACHE", "LICENSE-MIT")),
    ("az", "1.2.1"): ("rust/vendor/az-1.2.1", ("LICENSE-APACHE", "LICENSE-MIT")),
    ("byteorder", "1.5.0"): ("rust/vendor/byteorder-1.5.0", ("COPYING", "LICENSE-MIT", "UNLICENSE")),
    ("embedded-graphics-core", "0.4.0"): (
        "rust/vendor/embedded-graphics-core-0.4.0", ("LICENSE-APACHE", "LICENSE-MIT"),
    ),
    ("hifijson", "0.5.1"): ("rust/vendor/hifijson-0.5.1", ("LICENSE-MIT",)),
    ("lexical-parse-float", "1.0.6"): (
        "rust/vendor/lexical-parse-float-1.0.6", ("LICENSE.md", "LICENSE-APACHE", "LICENSE-MIT"),
    ),
    ("lexical-parse-integer", "1.0.6"): (
        "rust/vendor/lexical-parse-integer-1.0.6", ("LICENSE.md", "LICENSE-APACHE", "LICENSE-MIT"),
    ),
    ("lexical-util", "1.0.7"): ("rust/vendor/lexical-util-1.0.7", ("LICENSE-APACHE", "LICENSE-MIT")),
    ("miniz_oxide", "0.9.1"): (
        "rust/crates/xp-core/src/inflate/miniz", ("LICENSE", "LICENSE-APACHE.md", "LICENSE-MIT.md", "LICENSE-ZLIB.md"),
    ),
}
RUST_RUNTIME_NOTICES = (
    "LICENSE-APACHE", "LICENSE-MIT", "Unicode-3.0.txt", "compiler-builtins-LICENSE.txt",
)
RUST_PORT_NOTICES = (
    "rust/crates/xp-core/src/json/ARDUINOJSON-LICENSE.txt",
    "rust/crates/xp-display/LICENSE.freeink",
)
SDK_NOTICES = (
    "LICENSE", "NOTICE", "libs/assets/Icons/lucide/LICENSE",
    "libs/font/FreeInkFont/third_party/freetype/LICENSE.TXT",
    "libs/font/FreeInkFont/third_party/freetype/FTL.TXT",
)


def git(*args: str) -> str:
    return subprocess.check_output(
        ["git", *args], cwd=PROJECT_DIR, text=True
    ).strip()


def section(title: str, body: str) -> str:
    return f"\n{'=' * 72}\n{title}\n{'=' * 72}\n\n{body.rstrip()}\n"


def source_reference(directory: Path) -> str:
    metadata_path = directory / ".piopm"
    if metadata_path.is_file():
        metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
        spec = metadata["spec"]
        if spec.get("uri"):
            return spec["uri"]
        owner = spec["owner"]
        name = metadata["name"]
        version = metadata["version"]
        return (
            f"https://dl.registry.platformio.org/download/{owner}/library/"
            f"{name}/{version}/{name}-{version}.tar.gz"
        )
    # Git dependencies keep their exact URL and revision in platformio.ini.
    if directory.name == "JPEGDEC":
        return "See the JPEGDEC URL and commit in platformio.ini."
    raise ValueError(f"Missing source package metadata: {directory}")


def tree_notice(path: Path) -> str:
    return section(str(path), (PROJECT_DIR / path).read_text(encoding="utf-8-sig"))


def sdk_source_reference(revision: str) -> str:
    url = git("config", "--blob", "HEAD:.gitmodules", "--get", "submodule.freeink-sdk.url")
    return f"{url.removesuffix('.git')}/tree/{revision}"


def build_license(environment: str, repository: str, packages_dir: Path) -> str:
    revision = git("rev-parse", "HEAD")
    sdk_revision = git("rev-parse", "HEAD:freeink-sdk")
    if git("-C", "freeink-sdk", "rev-parse", "HEAD") != sdk_revision:
        raise ValueError("The SDK checkout differs from the recorded source revision.")
    source_url = f"https://github.com/{repository}"
    text = (
        f"{PRODUCT_NAME} firmware licenses\n\n"
        "Original CrossPoint code uses MIT, except where a file states other terms.\n"
        "Third-party code and assets keep their own licenses.\n"
        "The combined firmware executable uses GPLv3 because it includes wolfSSL.\n\n"
        f"Firmware source revision: {revision}\n"
        f"Notice collection environment: {environment}\n"
        f"Source archive: {source_url}/archive/{revision}.tar.gz\n"
        f"Source and patches: {source_url}/tree/{revision}\n"
        f"SDK source: {sdk_source_reference(sdk_revision)}\n"
        f"Build instructions: {source_url}/blob/{revision}/licenses/README.md\n\n"
        "GitHub's source archive omits SDK contents and downloaded libraries.\n"
        "Use the SDK revision and library source packages listed in this file.\n"
        "platformio.ini selects the platform, flags, and dependency patch scripts.\n"
    )
    text += section("CrossPoint MIT license", (PROJECT_DIR / "LICENSE").read_text())
    for path in sorted((PROJECT_DIR / "licenses").iterdir()):
        if path.is_file():
            text += section(f"licenses/{path.name}", path.read_text(encoding="utf-8"))

    text += section(
        "QRCode: source package",
        "https://github.com/ricmoo/QRCode\nPlatformIO release 0.0.1, patched in lib/QRCode.",
    )
    text += section(
        "adler2: source package", "https://static.crates.io/crates/adler2/adler2-2.0.1.crate",
    )
    for name, paths in VENDORED_LIB_NOTICES.items():
        if name in SOURCE_COMMENT_NOTICES:
            continue
        for path in map(Path, paths):
            if path.parent != Path("licenses"):
                text += tree_notice(path)
    for directory, filenames in RUST_CRATE_NOTICES.values():
        for filename in filenames:
            text += tree_notice(Path(directory) / filename)
    for path in RUST_PORT_NOTICES:
        text += tree_notice(Path(path))
    for filename in RUST_RUNTIME_NOTICES:
        text += tree_notice(Path("licenses/rust/sysroot") / filename)

    dependencies = PROJECT_DIR / ".pio" / "libdeps" / environment
    dependency_sources = []
    for name, filenames in LIBRARY_NOTICES.items():
        directory = dependencies / name
        dependency_sources.extend(
            path for path in (directory / "src").rglob("*")
            if path.suffix in {".h", ".c", ".cpp"}
        )
        text += section(f"{name}: source package", source_reference(directory))
        for filename in filenames:
            text += section(
                f"{name}/{filename}",
                (directory / filename).read_text(encoding="utf-8-sig"),
            )
        for path in sorted(directory.rglob("*")):
            if path.is_file() and path.name.upper() in {"LICENSE", "NOTICE", "COPYING"}:
                if path.parent != directory:
                    text += section(f"{name}/{path.relative_to(directory)}", path.read_text())

    framework = packages_dir / "framework-arduinoespressif32"
    text += section("Arduino-ESP32: source package", source_reference(framework))
    idf = packages_dir / "framework-espidf"
    if idf.is_dir():
        text += section("ESP-IDF: source package", source_reference(idf))
    text += section(
        "ESP-IDF source",
        "https://github.com/espressif/esp-idf/tree/v5.5.5\n"
        "Some platform libraries arrive as binaries. Their source obligations remain open.\n"
        "See licenses/README.md for the remaining license questions.",
    )

    sdk = PROJECT_DIR / "freeink-sdk"
    for filename in SDK_NOTICES:
        text += section(f"FreeInk SDK/{filename}", (sdk / filename).read_text())
    bmi270 = "libs/hardware/Imu/src/Bmi270ConfigFile.h"
    # The SDK stores the notice above the firmware blob as line comments.
    notice = re.search(
        r"^// Copyright .*\n(?://[^\n]*\n)+", (sdk / bmi270).read_text(), re.MULTILINE,
    )
    if notice is None:
        raise ValueError(f"Missing Bosch notice in FreeInk SDK/{bmi270}")
    text += section(f"FreeInk SDK/{bmi270}", notice.group())
    text += section(
        "FreeType credit",
        "This software is based in part on the work of the FreeType Team.",
    )

    # Preserve notices that vendored libraries keep in source comments.
    paths = [
        *(PROJECT_DIR / path for name in SOURCE_COMMENT_NOTICES for path in VENDORED_LIB_NOTICES[name]),
        sdk / "libs/font/FreeInkFont/third_party/stb/stb_truetype.h",
        sdk / "libs/font/FreeInkFont/third_party/freetype/src/base/fthash.c",
        sdk / "libs/font/FreeInkFont/third_party/freetype/include/freetype/internal/fthash.h",
        *framework.glob("cores/esp32/**/*.[ch]"),
        *framework.glob("cores/esp32/**/*.cpp"),
        *dependency_sources,
    ]
    tinyusb = packages_dir / "framework-arduinoespressif32-libs/esp32s3/include/arduino_tinyusb/tinyusb/src/tusb.h"
    if tinyusb.is_file():
        paths.append(tinyusb)
    for name in (
        "AsyncUDP", "DNSServer", "ESPmDNS", "Ethernet", "FS", "Hash", "Network",
        "NetworkClientSecure", "Preferences", "SPI", "WiFi", "Wire",
    ):
        paths.extend((framework / "libraries" / name / "src").rglob("*.h"))
        paths.extend((framework / "libraries" / name / "src").rglob("*.cpp"))
    notices = set()
    for path in sorted(paths):
        source = path.read_text(encoding="utf-8")
        for match in re.finditer(r"/\*.*?\*/", source, re.DOTALL):
            notice = match.group()
            if re.search(r"copyright|permission is|ALTERNATIVE [AB]", notice, re.IGNORECASE):
                if notice not in notices:
                    if path.is_relative_to(framework):
                        label = Path("Arduino-ESP32") / path.relative_to(framework)
                    elif path.is_relative_to(packages_dir):
                        label = path.relative_to(packages_dir)
                    else:
                        label = path.relative_to(PROJECT_DIR)
                    text += section(str(label), notice)
                    notices.add(notice)
    return text


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--env", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--packages-dir", type=Path,
        default=Path(os.environ.get("PLATFORMIO_CORE_DIR", Path.home() / ".platformio")) / "packages",
    )
    parser.add_argument(
        "--repository",
        default=os.environ.get("GITHUB_REPOSITORY", REPOSITORY_URL.removeprefix("https://github.com/")),
    )
    args = parser.parse_args()
    text = build_license(args.env, args.repository, args.packages_dir)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
