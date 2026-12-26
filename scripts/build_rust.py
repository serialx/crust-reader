"""Build the Rust C ABI archive before PlatformIO resolves linker inputs."""

import filecmp
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

Import("env")


def fail(message):
    print(f"Rust build: {message}", file=sys.stderr)
    env.Exit(1)


def short_calls(member, toolchain, objcopy):
    # ROM and IRAM helpers are out of range of a RISC-V jal from flash.
    # Give the Rust LTO object nearby tail jumps so the linker can shorten
    # each call. Each jump has its own section for --gc-sections. Only
    # redirect Rust's references, never the helper definitions themselves.
    # Keep direct heap_caps calls for the stack audit of allocator tails.
    helpers = """
        memcpy memset memmove memcmp strlen
        __mulsf3 __gtsf2 __floatunsisf __gesf2 __unordsf2 __divsf3
        __floatsisf __fixsfsi __addsf3 __ltsf2 __udivdi3 __subsf3
        __gtdf2 __gedf2 __lesf2 __divdi3 __fixunssfsi __muldf3
        __ashldi3 __extendsfdf2 __floatundisf __floatundidf __unorddf2
    """.split()
    assembler = shutil.which("riscv32-esp-elf-as", path=str(toolchain / "bin"))
    if not assembler:
        fail("target assembler is missing")
    from c3_jump_layout import sections_before_stubs

    linker = shutil.which("riscv32-esp-elf-ld", path=str(toolchain / "bin"))
    objdump = shutil.which("riscv32-esp-elf-objdump", path=str(toolchain / "bin"))
    if not linker or not objdump:
        fail("target linker or objdump is missing")
    # ld -r preserves first occurrence order. Empty declarations reserve
    # positions for the first half and the outlined helpers. Each function
    # remains separately collectable by the final linker.
    headers = subprocess.check_output([objdump, "-h", str(member)], text=True)
    source = "".join(f'.section "{name}","ax",@progbits\n' for name in sections_before_stubs(headers))
    jumps = member.with_name("rust_calls.o")
    source += "".join(
        f'.section .text.xp_call_{name},"ax",@progbits\n'
        f'.balign 2\n.globl xp_call_{name}\n.type xp_call_{name},@function\n'
        f'xp_call_{name}:\n  tail {name}\n.size xp_call_{name},.-xp_call_{name}\n'
        for name in helpers
    )
    subprocess.run([assembler, "-march=rv32imc_zicsr_zifencei", "-mabi=ilp32", "-o", str(jumps)],
                   input=source, text=True, check=True)
    rename = [f"--redefine-sym={name}=xp_call_{name}" for name in helpers]
    subprocess.run([objcopy, *rename, str(member)], check=True)
    # Keep relocations for the final link's relaxation and --gc-sections.
    ordered = member.with_name("ordered.o")
    subprocess.run([linker, "-r", "-o", str(ordered), str(jumps), str(member)], check=True)
    ordered.replace(member)


cargo = shutil.which("cargo")
if cargo is None:
    fail("cargo is missing from PATH; install the toolchain in docs/contributing/rust.md")

project = Path(env.subst("$PROJECT_DIR"))
workspace = project / "rust"
target_dir = Path(env.subst("$BUILD_DIR")) / "rust"
mcu = env.BoardConfig().get("build.mcu")
riscv = mcu in ("esp32c3", "esp32c61")
command = [cargo]
if riscv:
    target = "riscv32imac-unknown-none-elf" if mcu == "esp32c61" else "riscv32imc-unknown-none-elf"
elif mcu == "esp32s3":
    target = "xtensa-esp32s3-none-elf"
    rustup = shutil.which("rustup")
    if rustup is None or subprocess.run(
        [rustup, "run", "esp", "rustc", "--version"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    ).returncode != 0:
        fail("ESP32-S3 requires the esp toolchain; install espup and run espup install")
    command += ["+esp"]
else:
    fail(f"unsupported MCU {mcu!r}; no Rust target is configured")

command += ["build", "--locked", "--release", "-p", "xp-ffi", "--target", target]
sys.path.insert(0, str(project / "scripts"))
from gen_i18n import find_used_string_keys
from rust_display_features import display_features
from rust_sysroot import library

try:
    library([] if riscv else ["+esp"])
except (OSError, subprocess.CalledProcessError) as error:
    fail(f"{error}; check the Rust setup in docs/contributing/rust.md")

defines = env.ParseFlags(env.get("BUILD_FLAGS", [])).get("CPPDEFINES", [])
log_levels = [str(d[1]) if isinstance(d, (tuple, list)) and len(d) == 2 else None
              for d in defines if (d[0] if isinstance(d, (tuple, list)) else d) == "LOG_LEVEL"]
if len(log_levels) != 1 or log_levels[0] not in ("0", "1", "2"):
    fail(f"{env['PIOENV']} must specify exactly one -DLOG_LEVEL=0, 1 or 2 in build_flags")
serial_log = any((d[0] if isinstance(d, (tuple, list)) else d) == "ENABLE_SERIAL_LOG" for d in defines)
toolchain_package = "toolchain-riscv32-esp" if riscv else "toolchain-xtensa-esp-elf"
compiler_name = "riscv32-esp-elf-g++" if riscv else "xtensa-esp32s3-elf-g++"
compiler = Path(env.PioPlatform().get_package_dir(toolchain_package)) / "bin" / compiler_name
try:
    panel_features = display_features(
        defines, compiler, project / "freeink-sdk/libs/hardware/BoardConfig/include/PanelDrivers.h")
except (OSError, subprocess.CalledProcessError) as error:
    fail(f"cannot preprocess SDK panel selection: {error}\n{getattr(error, 'stderr', '')}")
env.Append(CPPDEFINES=["XP_SD_FONT_CATALOG"])
features = panel_features + ["sd-font-catalog", "complex-shaping"]
compare = "display-uc8253" in panel_features and any(
    d == "XP_FBF_COMPARE" or
    isinstance(d, (tuple, list)) and len(d) == 2 and d[0] == "XP_FBF_COMPARE" and str(d[1]) == "1"
    for d in defines
)
env["XP_SIMPLE_BAND_COMPARE"] = compare
env["XP_SSD1677_RESIDENT"] = "ssd1677-resident" in panel_features
if compare:
    features.append("simple-band-compare")
# Sticky inherits BOARD_HAS_PSRAM from the board manifest.
board_flags = env.BoardConfig().get("build.extra_flags", [])
board_defines = env.ParseFlags(board_flags).get("CPPDEFINES", []) + defines
has_psram = any((d[0] if isinstance(d, (tuple, list)) else d) == "BOARD_HAS_PSRAM" for d in board_defines)
if any((d[0] if isinstance(d, (tuple, list)) else d) == "CROSSPOINT_UI_ORACLE" for d in defines):
    # Test-only fixture staging for Rust screens; never in a shipped environment.
    features.append("ui-oracle")
if any((d[0] if isinstance(d, (tuple, list)) else d) == "ENABLE_SERIAL_CONTROL" for d in board_defines):
    features.append("serial-control")
if has_psram:
    features += ["paired-gray", "psram"]
if mcu == "esp32c61" or has_psram:
    features.append("vector-fonts")
if mcu == "esp32s3":
    disabled = any(
        isinstance(d, (tuple, list)) and len(d) == 2 and d[0] == "CROSSPOINT_ACCELERATED_IMAGES" and str(d[1]) == "0"
        for d in board_defines
    )
    if has_psram and not disabled:
        features.append("s3-images")
command += ["--features", ",".join(features)]
command += ["-Zbuild-std=core,alloc"]
if riscv:
    command += ["--offline"]
    if env["PIOENV"] in ("default", "ui_oracle") and os.environ.get("CRUST_CHECK_BUILD") == "1":
        command += ["-Ztrim-paths", "--config", 'profile.release.trim-paths="all"']

process_env = os.environ.copy()
process_env["XP_LOG_LEVEL"] = log_levels[0] if serial_log else "off"
process_env["XP_I18N_BUILTIN_LANGS"] = env.GetProjectOption("custom_i18n_builtin_langs", "all")
process_env["XP_I18N_STRIP_UNUSED"] = "1"
process_env["XP_I18N_EEGO_A4"] = "1" if "-DFREEINK_DEVICE_EEGO_A4=1" in env.GetProjectOption("build_flags") else "0"
process_env["PYTHON"] = env.subst("$PYTHONEXE")
# Same directories as xp-core/build.rs passes to the generator.
used_keys = find_used_string_keys([str(project / name) for name in ("src", "lib", "rust/crates")])
process_env["XP_I18N_USED_KEYS"] = hashlib.sha256("\n".join(sorted(used_keys)).encode()).hexdigest()
for name in ("FREEINK_UC8279X4_GRAY_SPEED", "FREEINK_UC8279X4_QUALITY_COVERAGE_PCT"):
    value = next((str(d[1]) for d in defines
                  if isinstance(d, (tuple, list)) and len(d) == 2 and d[0] == name), None)
    if value is None:
        process_env.pop(name, None)
    else:
        process_env[name] = value
if riscv:
    process_env["RUSTC_BOOTSTRAP"] = "1"
    # Preserve offline Rust backtraces in non-flashed DWARF before filtering EH.
    flags = ["-Cllvm-args=--force-dwarf-frame-section", "-Ctarget-feature=+relax"]
    if "CARGO_ENCODED_RUSTFLAGS" in process_env:
        process_env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(
            value for value in (process_env["CARGO_ENCODED_RUSTFLAGS"], *flags) if value
        )
    else:
        process_env["RUSTFLAGS"] = process_env.get("RUSTFLAGS", "") + " " + " ".join(flags)
process_env["CARGO_TARGET_DIR"] = str(target_dir)
# Setup is explicit: rustup must not fetch a missing pinned toolchain during pio.
process_env["RUSTUP_AUTO_INSTALL"] = "0"
try:
    # `pio check` and IDEs only ask for the build settings, not for an archive.
    if not env.IsIntegrationDump():
        subprocess.run(command, cwd=workspace, env=process_env, check=True)
        # Report the flags actually passed to xp-ffi, also for standalone port checks.
        (target_dir / "xp-log-level").write_text(process_env["XP_LOG_LEVEL"] + "\n")
except (OSError, subprocess.CalledProcessError) as error:
    fail(f"{error}; install the required toolchain first (docs/contributing/rust.md)")

library_dir = target_dir / target / "release"
# Keep Cargo's archive intact; only its LTO object is filtered in the link copy.
# Other archive members keep their original EH metadata.
if riscv:
    package = "framework-arduino-c61-skeleton-lib" if mcu == "esp32c61" else "framework-arduinoespressif32-libs"
    framework = Path(env.PioPlatform().get_package_dir(package))
    config = (framework / mcu / "sdkconfig").read_text()
    if "# CONFIG_ESP_SYSTEM_USE_EH_FRAME is not set" in config and not env.IsIntegrationDump():
        toolchain = Path(env.PioPlatform().get_package_dir("toolchain-riscv32-esp"))
        objcopy = shutil.which("riscv32-esp-elf-objcopy", path=str(toolchain / "bin"))
        ar = shutil.which("riscv32-esp-elf-ar", path=str(toolchain / "bin"))
        if objcopy is None or ar is None:
            fail("target objcopy/ar is missing")
        archive = library_dir / "libxp_ffi.a"
        library_dir = library_dir / "firmware"
        library_dir.mkdir(exist_ok=True)
        temporary = library_dir / "libxp_ffi.tmp.a"
        filtered = library_dir / "libxp_ffi.a"
        try:
            members = subprocess.check_output([ar, "t", str(archive)], text=True).splitlines()
            lto = [name for name in members if name.startswith("xp_ffi-") and name.endswith(".rcgu.o")]
            if len(lto) != 1:
                fail("expected one xp-ffi LTO object; review unwind filtering for this toolchain")
            shutil.copyfile(archive, temporary)
            with tempfile.TemporaryDirectory(dir=library_dir) as scratch:
                member = Path(scratch) / lto[0]
                member.write_bytes(subprocess.check_output([ar, "p", str(archive), lto[0]]))
                subprocess.run([objcopy, "--remove-section=.eh_frame", "--remove-section=.eh_frame_hdr",
                                str(member)], check=True)
                objects = [member]
                if mcu == "esp32c3":
                    short_calls(member, toolchain, objcopy)
                subprocess.run([ar, "rD", str(temporary), *map(str, objects)], check=True)
            if filtered.exists() and filecmp.cmp(temporary, filtered, shallow=False):
                temporary.unlink()
            else:
                temporary.replace(filtered)
        except (OSError, subprocess.CalledProcessError) as error:
            fail(f"cannot filter Rust unwind metadata: {error}")
env.Append(LIBPATH=[str(library_dir)], LIBS=["xp_ffi"])
# PlatformIO adds framework libraries after pre-scripts. Order at expansion time
# so libm/libgcc resolve existing firmware calls before Rust's weak builtins.
original_libflags = env["_LIBFLAGS"]


def rust_libflags(target, source, env, for_signature):
    libraries = [library for library in env["LIBS"] if library != "xp_ffi"]
    link_env = env.Override({"LIBS": libraries + ["xp_ffi"]})
    return link_env.subst(original_libflags, target=target, source=source)


env["_RUST_LIBFLAGS"] = rust_libflags
env["_LIBFLAGS"] = "${_RUST_LIBFLAGS}"
env.Append(CPPPATH=[str(workspace / "crates" / "xp-ffi" / "include")])
# The SDK factory owns the storage sized by the Rust display ABI.
def panel_factory(build_env, node):
    header = workspace / "crates" / "xp-display" / "include" / "xp_display.h"
    build_env.Depends(node.get_abspath() + ".o", str(header))
    return node


env.AddBuildMiddleware(panel_factory, "*/driver/RustPanelDriver.cpp")
# Track the real archive so Rust-only edits relink the ELF without a stamp file.
archive_path = str(library_dir / "libxp_ffi.a")
if env["PIOENV"] == "default" and os.environ.get("CRUST_CHECK_BUILD") == "1":
    env["CRUST_CHECK_ARCHIVE"] = archive_path
else:
    # PioArduino sets PROGNAME to firmware only after this pre-script.
    env.Depends("$BUILD_DIR/firmware.elf", archive_path)
