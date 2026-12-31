"""Build and run one continuous X3 shipping boot with the Mac's native C++ ABI."""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import resource
import shlex
import subprocess
import sys
import time

import card
import kit
import keyboard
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
    "runtime.notify_render", "runtime.light_state", "runtime.screenshot_source", "runtime.delay_ms",
    "resources.screenshot_file", "resources.screenshot_paint", "resources.screenshot_write",
    "epub.file_seek", "epub.file_read", "epub.file_write", "epub.file_position", "epub.file_flush",
    "epub.storage_write_file_atomic",
    "epub.path_remove", "epub.path_rename", "epub.cache_lock", "epub.cache_unlock",
    "epub.build_allocator", "epub.hyphen_language", "epub.has_sync_credentials", "epub.wifi_connected",
    "epub.render_geometry", "epub.render_margins", "epub.render_physical_operation", "epub.render_busy",
    "epub.input_sources", "epub.input_facts", "runtime.frontlight_present",
    "radio.now", "radio.connected", "radio.connecting", "radio.scanning",
    "radio.probe", "radio.profile", "bus.abi_version", "bus.struct_size", "bus.ctx",
    "bus.cmd", "bus.data8", "bus.txn_begin", "bus.txn_write", "bus.txn_end", "bus.reset",
    "detection.ctx", "detection.read", "detection.diagnostic",
    "imu.ctx", "imu.operation", "imu.millis", "imu.diagnostic",
    "resources.font_owner", "resources.language",
    "epub.file_close", "epub.native_path_hash", "epub.path_remove_tree", "resources.path_exists",
    "clipping.open", "clipping.identity",
    "epub.clipping_physical", "radio.compiledIn", "radio.running", "radio.stopping", "radio.hold",
    "resources.buffer_allocate", "resources.buffer_release", "resources.settings_snapshot", "resources.popup_facts", "resources.theme_snapshot", "resources.refresh",
    "epub.log_enabled", "epub.log", "epub.display_source", "epub.render_physical_query", "epub.input_snapshot", "epub.input_screen_point",
    "epub.popup_open", "epub.popup_active", "epub.popup_input", "epub.popup_show", "epub.popup_close", "epub.status_facts", "epub.text_storage",
    "epub.heap_snapshot", "epub.fonts_ensure_loaded", "epub.framebuffer_lend", "epub.framebuffer_restore",
    "epub.protection_index", "epub.file_size", "epub.file_open_read", "epub.file_open_write", "epub.path_mkdir",
    "epub.child_wait_paint", "epub.child_list_theme", "epub.render_orientation",
    "runtime.now_ms", "runtime.render_lock", "runtime.render_try_lock", "runtime.render_unlock",
    "runtime.model_lock", "runtime.model_unlock",
    "runtime.sleep_enter", "runtime.input_poll", "runtime.input_mapped_query", "runtime.input_power_suppressed", "runtime.loop_settings",
    "runtime.display_geometry", "runtime.header_back_clear", "runtime.display_poll", "runtime.diagnostic",
    "runtime.power_context", "runtime.tilt_context", "runtime.wifi_active", "runtime.console_service",
    "runtime.battery_capacity_step", "runtime.raw_input_sample", "runtime.memory_diagnostic",
    "bus.plane", "bus.cmd_data", "bus.clock_ms", "bus.delay_ms", "bus.busy_level", "bus.busy_wait", "bus.refresh_wait",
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


def link(out, archive, libraries, objects):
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
    table = out / "callbacks.inc"
    definitions = "".join(f"STOP({key});\n" for key in slots)
    if not table.exists() or table.read_text() != definitions:
        table.write_text(definitions)
    binary = out / "probe"
    for name in ["probe", "output", "documents", "samples", "fonts"]:
        objects.append(kit.compile_object(cxx, NATIVE / f"{name}.cpp", out))
    (out / "trace.s").write_text("\n".join(kit.traces(platform.machine())) + "\n")
    subprocess.run(["clang", "-c", out / "trace.s", "-o", out / "trace.o"], check=True)
    objects.append(out / "trace.o")
    command = [*cxx, *objects, archive, *libraries, "-Wl,-dead_strip", "-o", binary]
    # Keep C++ imports in Mach-O spelling so a stop can bind the exact symbol.
    driver = shlex.split(subprocess.run([*command, "-###"], stderr=subprocess.PIPE,
                                       text=True, check=True).stderr.splitlines()[-1])
    driver.remove("-demangle")
    trial = subprocess.run(driver, stderr=subprocess.PIPE, text=True)
    missing = set(re.findall(r'^  "_(\w+)", referenced from:', trial.stderr, re.M))
    if "protect_data" not in missing:
        raise RuntimeError(trial.stderr)
    missing.remove("protect_data")
    globals_ = {"_ZN10HalStorage8instanceE", "_ZN13HalFrontlight8instanceE",
                "_ZN3xtc13RustXtcParser14progressLeavesE", "xtcImageLeaves", "CLIPPING_PHYSICAL",
                "WiFi", "halTiltSensor", "_ZN10Hyphenator14cachedLanguageE", "_ZN2ko7bindingE"}
    data = sorted(name for name in missing if name.startswith("XP_") or name in globals_)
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
    # Avoid rebuilding the archive after edits which leave the used keys intact.
    sys.path.insert(0, str(ROOT / "scripts"))
    from gen_i18n import find_used_string_keys
    used = find_used_string_keys([str(ROOT / name) for name in ("src", "lib", "rust/crates")])
    env["XP_I18N_USED_KEYS"] = hashlib.sha256("\n".join(sorted(used)).encode()).hexdigest()
    build_archive = cargo
    if os.environ.get("CRUST_SIM_QUICK") == "1":
        env.update(CARGO_PROFILE_RELEASE_LTO="off", CARGO_PROFILE_RELEASE_INCREMENTAL="true",
                   CARGO_PROFILE_RELEASE_DEBUG="2", CARGO_PROFILE_RELEASE_OPT_LEVEL="0")
        build_archive = ["cargo", "--config", "profile.release.package.xp-ffi.opt-level=0", *cargo[1:]]
    output = subprocess.check_output([*build_archive, "--target", host, "-p", "xp-ffi", "--features", FEATURES,
                                      "--message-format=json-render-diagnostics"], cwd=RUST, env=env, text=True)
    keys, = (Path(msg["out_dir"]) for msg in map(json.loads, output.splitlines())
             if msg["reason"] == "build-script-executed" and "/xp-core-" in msg["out_dir"])
    build = ROOT / "build/test"
    libraries = sys.argv[2:] or [build / "libshipping_card.a", build / "sdfat_names/libshipping_sdfat.a"]
    archive = out / host / "release/libxp_ffi.a"
    objects = kit.build(out, keys, Path(libraries[0]).parent)
    objects.append(keyboard.build(kit, kit.board_flags(out / "packed", keys), out, archive))
    binary = link(out, archive, libraries, objects)
    keyboard.check(binary)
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
    for mode in ["missing", "refuse", "full", "held", "declined", "stale", "boot", "boot"]:
        seed = card.restore(image, mode)
        events.with_suffix(".replay").unlink(missing_ok=True)
        start = time.perf_counter()
        cpu = child_cpu()
        result = subprocess.run([binary, mode, held if mode == "held" else case, image, events],
                                stdout=subprocess.PIPE, text=True)
        print(f"{mode} wall {time.perf_counter() - start:.6f}s CPU {child_cpu() - cpu:.6f}s")
        trace = result.stdout
        (out / f"{mode}.log").write_text(trace)
        stopped = any(line.startswith("stop ") for line in trace.splitlines())
        if result.returncode or stopped or "log I FBF Boot bands=28" not in trace:
            raise ValueError(f"{mode} ended at {trace[-420:]}")
        if ("Recovery firmware mode" in trace) != (mode == "held"):
            raise ValueError(f"{mode} recovery button")
        fault = mode in ("declined", "stale")
        card.check(image, "boot" if fault else mode, *seed, trace)
        if fault:
            if (f"source {mode}" not in trace or "Home unpublished" not in trace
                    or "xp_native_source_publish" in trace or trace.count("call xp_display_execute_source") != 1):
                raise ValueError(f"{mode} must leave splash displayed")
            print(f"{mode} source left splash displayed")

        if mode != "boot":
            continue
        if "Home withdrawn" not in trace or "log I FBF Home bands=35" not in trace:
            raise ValueError("Home publication or withdrawal missing")
        if not trace.endswith("call xp_native_shape_lock\ncall xp_native_shape_lock\ncall xp_native_sd_free\n"):
            raise ValueError("font registry teardown")
        replay = events.with_suffix(".replay").read_bytes()
        current = trace, events.read_bytes(), replay
        if first is None:
            first = current
        elif first != current:
            raise ValueError("non-repeatable X3 boot")
    subprocess.run([runner, binary], input=trace, text=True, check=True)
    wire.check(recorder, events, replay)
    card.sectors(image)


def child_cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


if __name__ == "__main__":
    main()
