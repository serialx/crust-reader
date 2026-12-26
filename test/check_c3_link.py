"""Check a C3 firmware.map against the SDK configuration used to link it.

After building default or gh_release, run
    python3 test/check_c3_link.py .pio/build/default/firmware.map
Use --sdkconfig when the framework packages are outside the PlatformIO home.
"""

import argparse
import os
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from c3_jump_layout import check_reach
from link_map import checked_map


def check(config, link_map):
    lines = set(config.splitlines())
    if 'CONFIG_IDF_TARGET="esp32c3"' not in lines:
        raise ValueError("expected the generated esp32c3 sdkconfig")
    for name in ("COMPILER_CXX_EXCEPTIONS", "MBEDTLS_CAMELLIA_C", "LWIP_IP_FORWARD",
                 "ESP_WIFI_FTM_ENABLE", "COMPILER_SAVE_RESTORE_LIBCALLS"):
        if f"# CONFIG_{name} is not set" not in lines or f"CONFIG_{name}=y" in lines:
            raise ValueError(f"expected CONFIG_{name} disabled")
    # NAPT disappears from Kconfig entirely when forwarding is disabled.
    if "CONFIG_LWIP_IPV4_NAPT=y" in lines:
        raise ValueError("expected CONFIG_LWIP_IPV4_NAPT disabled")

    # GNU ld also lists symbols in discarded sections and cross-references.
    # Only match definitions assigned addresses in the live map.
    _, _, live = link_map.partition("Linker script and memory map")
    live, _, _ = live.partition("Cross Reference Table")
    symbols = set(re.findall(r"^[ \t]+0x[0-9a-f]+[ \t]+(\w+)[ \t]*$", live, re.MULTILINE))
    if "app_main" not in symbols or "_heap_start = ABSOLUTE" not in live:
        raise ValueError("expected a complete firmware linker map")
    removed = {
        "__cxa_throw", "__cxa_allocate_exception", "__gxx_personality_v0",
        "pow", "log", "__ieee754_pow", "__ieee754_log",
        "ftm_initiator_start_session", "ftm_create_responder_session",
    }
    for symbol in sorted(symbols):
        if symbol in removed or symbol.startswith(("_Unwind_", "mbedtls_camellia_", "ip_napt_")):
            raise ValueError(f"unexpected linked symbol {symbol}")


if __name__ == "__main__":
    core = Path(os.environ.get("PLATFORMIO_CORE_DIR", Path.home() / ".platformio"))
    packages = Path(os.environ.get("PLATFORMIO_PACKAGES_DIR", core / "packages"))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("map", type=Path)
    parser.add_argument("--sdkconfig", type=Path,
                        default=packages / "framework-arduinoespressif32-libs/esp32c3/sdkconfig")
    args = parser.parse_args()
    try:
        link_map = checked_map(args.map.with_suffix(".elf"), args.map)
        check(args.sdkconfig.read_text(encoding="utf-8"), link_map)
        print(f"C3 Rust JAL slack {check_reach(link_map)} B")
    except (OSError, ValueError) as error:
        parser.error(str(error))
