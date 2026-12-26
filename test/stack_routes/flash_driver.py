"""Bound the ESP-IDF partition calls that FlashBlobCache makes below a text paint.

The driver calls its chip, host and system layers through tables. Each such
call is bound by the field that its source statement names, to every linked
function that a table can hold there. An unknown field, ROM call or cycle
stops the audit.
"""

import re
from functools import cache
from pathlib import Path

from linked import require

CALLS = tuple("esp_partition_" + n for n in ("erase_range", "find_first", "mmap", "munmap", "read", "write"))
ROOT = Path(__file__).resolve().parents[2]

# rom_spiflash_api_funcs in esp_flash_api.c, and the main chip's system table
# esp_flash_spi1_default_os_functions in spi_flash_os_func_app.c.
API = dict(chip_check="detect_spi_flash_chip|check_chip_pointer_default", start="spiflash_start_default",
           end="spiflash_end_default", flash_end_flush_cache="flash_end_flush_cache|spiflash_end_default")
SYSTEM = dict(start="spi1_start", end="spi1_end", region_protected="main_flash_region_protected", delay_us="delay_us",
              get_temp_buffer="get_buffer_malloc", release_temp_buffer="release_buffer_malloc",
              check_yield="spi_flash_os_check_yield", set_flash_op_status="main_flash_op_status")
SYSTEM["yield"] = "spi_flash_os_yield"
# Fields whose functions have another name.
CHIP = dict(set_chip_write_protect="set_write_protect", get_chip_write_protect="get_write_protect",
            program_page="page_program", get_chip_caps="get_caps", sus_setup="suspend_cmd_conf")
HOST = dict(host_status="check_status", sus_setup="setup_read_suspend", dev_config="device_config",
            read_id="read_id_hs", read_status="read_status_hs")
MACROS = dict(SET_FLASH_ERASE_STATUS="os_func->set_flash_op_status(", CHECK_WRITE_ADDRESS="os_func->region_protected(")
# No chip table sets it, and the call is behind num_protectable_regions != 0.
EMPTY = {"get_protected_regions"}

# The one function that each of these pointers holds here, as in physical.py.
TYPED = {"systimer_hal.ticks_to_us(": "systimer_ticks_to_us", "pool_walker(": "multi_heap_get_info_tlsf"}

# Bytes below a ROM call, read from the three ESP32-C3 ROM images of
# tool-esp-rom-elfs. The cache calls run one more table function without a frame.
ROM = {n: 64 for n in ("Cache_Invalidate_Addr", "Cache_Resume_ICache", "Cache_Suspend_ICache",
                       "Cache_Freeze_ICache_Disable", "Cache_Freeze_ICache_Enable", "Cache_Get_ICache_Line_Size")}
ROM |= dict(itoa=80, __utoa=80)
ROM |= dict.fromkeys(("esprv_int_enable", "esprv_int_disable", "__bswapdi2", "__ffssi2", "__clzsi2", "__lshrdi3", "esp_rom_delay_us", "esp_rom_get_cpu_ticks_per_us",
                      "memcmp", "memcpy", "memset", "strcat", "strcmp", "strlen", "strncpy"), 0)

# Calls that these partition calls cannot take, with the reason.
NEVER = {
    # font_shape/device.rs Device::map returns before the driver without a free 256-byte
    # block. The other lines need wrong arguments, an unmapped address or all 128
    # MMU pages. A full app slot takes 100 and two faces take 4.
    "esp_log", "esp_log_timestamp",
    "esp_rom_printf",  # Broken heap block or driver state.
    "esp_flash_write_encrypted", "esp_flash_read_encrypted", "is_partition_encrypted",  # partitions.csv has no such flag.
    # The Arduino start reads the table for nvs, long before a paint.
    "ensure_partitions_loaded",
    "heap_caps_alloc_failed",  # A hook that nothing installs.
}
PREMISES = (("rust/crates/xp-ffi/src/font_shape/device.rs",
             r"Self::largest_block\(\) < 256 \{\s+return core::ptr::null\(\);\s+}.*xp_native_shape_map\("),
            ("src/FontShaping.cpp", r"xp_native_shape_map\(.*FlashBlobCache::acquire\("),
            ("partitions.csv", r"spiffs,\s+data, spiffs,\s+0xc90000,0x360000,\s"))
FATAL = ("abort", "__assert_func", "__stack_chk_fail", "esp_system_abort", "_esp_error_check_failed", "panic_abort",
         "vApplicationStackOverflowHook")
INDIRECT = re.compile(r"(rom_spiflash_api_funcs|chip_drv|driver|os_func)->(\w+)\(")


def base(name):
    """Drop the suffix of a compiler copy such as .part.0."""
    return re.split(r"\.(?:part|constprop|isra|cold)\b", name)[0]


class Driver:
    def __init__(self, functions, direct, traces, root=ROOT):
        self.functions, self.direct, self.traces = functions, direct, traces
        self.sources, self.active = {}, []
        for path, text in PREMISES:
            require(re.search(text, (root / path).read_text(), re.S), f"Review the flash driver premise: {path}")

    def statement(self, location):
        path, _, line = location.split(" ")[0].rpartition(":")
        if path not in self.sources:
            file = Path(path)
            require(file.is_file(), f"Missing ESP-IDF source: {path}")
            self.sources[path] = file.read_text().splitlines()
        return self.sources[path][int(line) - 1].strip()

    def targets(self, text):
        for macro, call in MACROS.items():
            text = text.replace(macro + "(", call)
        for call, target in TYPED.items():
            if call in text:
                return (target,)
        found = INDIRECT.search(text)
        require(found, f"Unbound flash driver call: {text}")
        table, field = found.groups()
        if field in EMPTY:
            return ()
        if table == "chip_drv":
            pattern = r"spi_flash_chip_[a-z]+(?:_opi)?_" + CHIP.get(field, field)
        elif table == "driver":
            pattern = r"(?:spi_flash_hal|memspi_host)_" + HOST.get(field, field)
        else:
            known = API if table == "rom_spiflash_api_funcs" else SYSTEM
            require(field in known, f"Unknown flash driver field: {text}")
            pattern = known[field]
        names = [n for n in self.functions if re.fullmatch(pattern, base(n))]
        require(names, f"No linked flash driver target: {text}")
        return names

    @cache
    def tail(self, n):
        """Return the deepest chain from n with its bytes."""
        if n not in self.functions:
            require(n in ROM, f"Unknown ROM call in the flash driver: {n}")
            return ROM[n], (n,)
        require(n not in self.active, f"Recursive flash driver route at {n}: {self.active}")
        row = self.functions[n]
        children = set(self.direct[n]) - {n}
        children |= {c["name"] for c in row["calls"] if c.get("target") and c["name"] and "+0x" not in c["name"]} - {n}
        # The allocator, the lock and the scheduler have no indirect call on this
        # route. Their hooks are in NEVER.
        for _, _, locations in self.traces.get(n, ()):
            children.update(self.targets(self.statement(locations[0])))
        self.active.append(n)
        best = 0, ()
        for child in sorted(children):
            if base(child) not in NEVER and child not in FATAL:
                best = max(best, self.tail(child))
        self.active.pop()
        return (row["frame"] or 0) + best[0], (n, *best[1])
