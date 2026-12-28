"""Build and run one continuous X3 shipping boot with the Mac's native C++ ABI."""
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import resource
import time

import card
import wire

HERE = Path(__file__).resolve().parent
RUST = HERE.parents[1]
ROOT = RUST.parent
NATIVE = HERE / "native"
FEATURES = ("band-only,display-ssd1677,display-uc8179,display-uc8253,display-uc8279-x3,"
            "display-uc8279-x4,ssd1677-resident,sd-font-catalog,complex-shaping")
TABLES = {
    "radio": "Services", "bus": "XpDisplayBus",
    "detection": "XpHalDetectServices", "imu": "XpHalTiltServices",
    "resources": "XpAppResources", "runtime": "XpAppRuntime", "epub": "XpEpubLeaves",
    "clipping": "XpClippingPhysical",
}
# Every field outside this set gets an ABI-typed fatal body. Reject new data fields.
SERVED = {
    "radio.probe", "radio.profile", "bus.abi_version", "bus.struct_size", "bus.ctx",
    "bus.cmd", "bus.data8", "bus.txn_begin", "bus.txn_write", "bus.txn_end", "bus.reset",
    "detection.ctx", "detection.read", "detection.diagnostic",
    "imu.ctx", "imu.operation", "imu.millis", "imu.diagnostic",
    "resources.font_owner", "resources.language",
    "epub.clipping_physical",
}


def callbacks(headers):
    for table, name in TABLES.items():
        pattern = (r"struct Services \{([^{}]*)\};" if table == "radio" else
                   rf"typedef struct(?: {name})? \{{([^{{}}]*)\}} {name};")
        body, = re.findall(pattern, headers)
        for field in body.split(";"):
            if not field.strip():
                continue
            function = re.search(r"\(\*(\w+)\)\(", field)
            member = function[1] if function else field.split()[-1]
            key = f"{table}.{member}"
            if key not in SERVED:
                yield key  # A non-function member fails C++ template instantiation.


def stops(functions, arch):
    # An assembly tail call has no argument or return-type assumptions about the caller.
    for name in functions:
        label = f"L_name_{name}"
        yield f'.cstring\n{label}: .asciz "{name}"\n.text\n.p2align 2\n.globl _{name}\n_{name}:'
        if arch == "arm64":
            yield f"adrp x0, {label}@PAGE\nadd x0, x0, {label}@PAGEOFF\nb _unserved"
        elif arch == "x86_64":
            yield f"leaq {label}(%rip), %rdi\njmp _unserved"
        else:
            raise ValueError(arch)


def link(out, archive, libraries):
    out.mkdir(parents=True, exist_ok=True)
    version = re.search(r"^version = (\S+)", (ROOT / "platformio.ini").read_text(), re.M)[1]
    cxx = ["clang++", "-std=c++20", "-DFREEINK_BAND_ONLY=1", "-DXP_SD_FONT_CATALOG",
           "-DARDUINO", f'-DCROSSPOINT_VERSION="{version}"', f"-I{out}",
           *(f"-I{p}" for p in (RUST / "crates").glob("*/include")),
           *(f"-I{ROOT}/lib/{d}" for d in ("Branding", "BlePageTurner/include", "BlePageTurner/src",
                                            "HttpHeader", "KOReaderSync", "EpdFont"))]
    headers = subprocess.check_output([*cxx, "-E", "-P", "-x", "c++", "-"],
                                      input='#include "xp_epub_session.h"\n#include "BleRust.h"\n#include "xp_display.h"\n', text=True)
    slots = list(callbacks(headers))
    (out / "callbacks.inc").write_text("".join(f"STOP({key});\n" for key in slots))
    binary = out / "probe"
    objects = []
    for name in ["probe", "documents", "samples", "panel", "fonts"]:
        obj = out / f"{name}.o"
        subprocess.run([*cxx, "-c", NATIVE / f"{name}.cpp", "-o", obj], check=True)
        objects.append(obj)
    command = [*cxx, *objects, archive, *libraries, "-Wl,-dead_strip", "-o", binary]
    trial = subprocess.run(command, stderr=subprocess.PIPE, text=True)
    missing = set(re.findall(r'^  "_(\w+)", referenced from:', trial.stderr, re.M))
    if "protect_data" not in missing:
        raise RuntimeError(trial.stderr)
    missing.remove("protect_data")
    data = sorted(name for name in missing if name.startswith("XP_"))
    functions = sorted(missing.difference(data))
    (out / "data.inc").write_text("".join(f"DATA({key})\n" for key in data))
    (out / "stops.s").write_text("\n".join(stops(functions, platform.machine())) + "\n")
    subprocess.run([*command, NATIVE / "data.cpp", out / "stops.s"], check=True)
    (out / "missing.txt").write_text("".join(f"{kind} {name}\n" for kind, names in
        [("function", functions), ("data", data), ("callback", slots)] for name in names))
    print(f"Named stops, {len(functions)} functions, {len(data)} data, {len(slots)} callbacks", flush=True)
    return binary


def main():
    host = re.search(r"^host: (.+)", subprocess.check_output(["rustc", "-vV"], text=True), re.M)[1]
    out = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else RUST / "target" / "sim"
    cargo = ["cargo", "build", "--release", "--locked", "--target-dir", out]
    # Only this subprocess sees the shipping selection. Workspace tests retain their fixtures.
    env = dict(os.environ, RUSTFLAGS="--cfg crust_shipping", XP_LOG_LEVEL="1",
               XP_I18N_BUILTIN_LANGS="all", XP_I18N_STRIP_UNUSED="1", XP_I18N_EEGO_A4="0")
    subprocess.run([*cargo, "--target", host, "-p", "xp-ffi", "--features", FEATURES],
                   cwd=RUST, env=env, check=True)
    build = ROOT / "build/test"
    libraries = sys.argv[2:] or [build / "libshipping_card.a", build / "sdfat_names/libshipping_sdfat.a"]
    binary = link(out, out / host / "release/libxp_ffi.a", libraries)
    subprocess.run([*cargo, "-p", "crust-sim"], cwd=RUST, check=True)
    runner = out / "release/crust-sim"
    recorder = wire.build(out)
    image, events = out / "card.img", out / "events"
    case = card.CASE / "case.txt"
    held = out / "held.txt"
    held.write_text(re.sub(r"^buttons .*", (card.CASE / "held-buttons.txt").read_text().strip(),
                           case.read_text(), flags=re.M))
    # An unrecorded hardware probe must stop before the card is mounted.
    unknown = out / "uncached.txt"
    unknown.write_text(re.sub(r"^identity .*", "identity 0 0", case.read_text(), flags=re.M))
    probe = subprocess.run([binary, "uncached", unknown, image, events], stdout=subprocess.PIPE, text=True)
    if probe.returncode != 86 or not probe.stdout.endswith("stop detection.probe\n"):
        raise ValueError("missing identity must stop at detection.probe")
    print("uncached identity stopped at detection.probe")
    first = None
    for mode in ["missing", "refuse", "full", "held", "boot", "boot"]:
        seed = card.restore(image, mode)
        start = time.perf_counter()
        cpu = child_cpu()
        result = subprocess.run([binary, mode, held if mode == "held" else case, image, events],
                                stdout=subprocess.PIPE, text=True)
        print(f"{mode} wall {time.perf_counter() - start:.6f}s CPU {child_cpu() - cpu:.6f}s")
        trace = result.stdout
        (out / f"{mode}.log").write_text(trace)
        if result.returncode != 86 or not trace.endswith("stop xp_reader_view\n"):
            raise ValueError(f"{mode} ended at {trace[-420:]}")
        if ("Recovery firmware mode" in trace) != (mode == "held"):
            raise ValueError(f"{mode} recovery button")
        card.check(image, mode, *seed, trace)
        if mode != "boot":
            continue
        if first is None:
            first = trace, events.read_bytes()
        elif first != (trace, events.read_bytes()):
            raise ValueError("non-repeatable X3 boot")
    subprocess.run([runner, binary], input=trace, text=True, check=True)
    wire.check(recorder, events)


def child_cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


if __name__ == "__main__":
    main()
