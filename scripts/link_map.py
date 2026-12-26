"""Pair a GNU ld map with its firmware ELF, including SCons cache restores."""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess


def checked_map(elf, path=None, prefix=None):
    path = path or elf.with_suffix(".map")
    text = path.read_text(errors="replace")
    _, _, live = text.partition("Linker script and memory map")
    live = live.partition("Cross Reference Table")[0]
    mismatch = f"{path} does not match {elf}"
    if not live or not re.search(r"^\.flash\.text\s+0x", live, re.M):
        raise ValueError(f"{mismatch}: missing firmware .flash.text (compiler probe?)")
    if prefix is None:
        home = Path(os.getenv("PLATFORMIO_CORE_DIR", Path.home() / ".platformio"))
        packages = Path(os.getenv("PLATFORMIO_PACKAGES_DIR", home / "packages"))
        prefix = "riscv32-esp-elf-"
        if not shutil.which(prefix + "objdump"):
            prefix = str(packages / "toolchain-riscv32-esp/bin" / prefix)
    result = subprocess.run([prefix + "objdump", "-ht", elf], text=True, capture_output=True)
    if result.returncode:
        raise ValueError(f"{mismatch}: {result.stderr.strip()}")
    sections = {name: (int(start, 16), int(size, 16)) for name, size, start in re.findall(
        r"^\s*\d+ (\.\S+)\s+([\da-f]+)\s+([\da-f]+)", result.stdout, re.M)}
    mapped = {name: (int(start, 16), int(size, 16)) for name, start, size in re.findall(
        r"^(\.\S+)\s+(0x[\da-f]+)\s+(0x[\da-f]+)", live, re.M)}
    for name in (".flash.text", ".iram0.text", ".flash.rodata", ".dram0.data", ".dram0.bss", ".flash.appdesc"):
        if name == ".flash.text" or name in sections:
            if name not in sections or sections[name] != mapped.get(name):
                raise ValueError(f"{mismatch}: different {name} extent")
    # Some symbols share an address, so index by name.
    anchors = re.findall(r"^([\da-f]+) .+\s(app_main|call_start_cpu0|esp_restart|_heap_start)$",
                         result.stdout, re.M)
    addresses = {name: int(addr, 16) for addr, name in re.findall(
        r"^ +0x([\da-f]+) +(app_main|call_start_cpu0|esp_restart|_heap_start)\b", live, re.M)}
    if not anchors:
        raise ValueError(f"{mismatch}: no firmware symbols")
    for addr, name in anchors:
        if addresses.get(name) != int(addr, 16):
            raise ValueError(f"{mismatch}: different {name} address")
    return text


def pair_map(elf, cache, linked):
    """Only a real link may publish a map. Never trust a leftover on a cache hit."""
    path = elf.with_suffix(".map")
    saved = cache / hashlib.sha256(elf.read_bytes()).hexdigest()
    if linked:
        data = path.read_bytes()
        cache.mkdir(parents=True, exist_ok=True)
        temporary = saved.with_suffix(f".{os.getpid()}.tmp")
        temporary.write_bytes(hashlib.sha256(data).digest() + data)
        temporary.replace(saved)
        return
    if saved.is_file():
        record = saved.read_bytes()
        data = record[32:]
        if record[:32] == hashlib.sha256(data).digest():
            if not path.exists() or path.read_bytes() != data:
                path.write_bytes(data)
            return
    path.unlink(missing_ok=True)
    raise ValueError(f"no matching map for {elf}, remove the ELF and rebuild with an empty SCons cache")
