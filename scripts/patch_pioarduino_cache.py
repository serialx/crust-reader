import hashlib
import importlib.util
import os
import sys
from pathlib import Path


COMPONENT_OPTIONS = ("custom_component_add", "custom_component_remove", "custom_component_constraints")


def cache_matches(requested, cached_request):
    return bool(requested.strip()) and requested.strip() == cached_request.strip()


def build_cache_request(requested, memory_fingerprint, component_options):
    # Component changes apply only while the core is rebuilt, so they are part of the key.
    if not requested.strip():
        return ""
    # One entry per line, as pioarduino parses these options.
    components = "".join(
        f"\n{name}=" + ",".join(line.strip() for line in value.splitlines() if line.strip())
        for name, value in component_options
        if value.strip()
    )
    return requested.strip() + memory_fingerprint + components


if "--self-test" in sys.argv:
    assert cache_matches("CONFIG_A=y\nCONFIG_B=n", "CONFIG_A=y\nCONFIG_B=n")
    assert not cache_matches("CONFIG_A=y", "CONFIG_A=y\nCONFIG_B=n")
    def removing(value, requested="CONFIG_A=y"):
        return build_cache_request(requested, "fp", [("custom_component_remove", value)])

    assert removing("") == "CONFIG_A=yfp"
    assert removing("a/b", requested="") == ""
    assert removing("\n  a/b\n") == removing("a/b")
    assert removing("a/b") != removing("a/b\nc/d")
    assert removing("a/b\nc/d") != removing("a/b c/d")

    def pinned(version):
        return build_cache_request("CONFIG_A=y", "fp", [
            ("custom_component_constraints", f"espressif/mdns=={version}")
        ])

    assert not cache_matches(pinned("1.16.1"), pinned("1.16.0"))
    assert not cache_matches(pinned("1.16.1"), removing(""))
    raise SystemExit(0)


Import("env")  # noqa: F821 -- provided by PlatformIO

platform = env.PioPlatform()
builder = Path(platform.get_dir()) / "builder" / "frameworks" / "arduino.py"
source = builder.read_text(encoding="utf-8")
# The package already stores libraries per chip; only its cache-presence check is global.
old_check = '''flag_any_custom_sdkconfig = (FRAMEWORK_LIB_DIR is not None and 
                            exists(str(Path(FRAMEWORK_LIB_DIR) / "sdkconfig")))'''
new_check = '''flag_any_custom_sdkconfig = (
    FRAMEWORK_LIB_DIR is not None
    and exists(str(Path(FRAMEWORK_LIB_DIR) / chip_variant / "sdkconfig.orig"))
)'''

# pioarduino 55.03.39 removed trailing whitespace from the same expression.
if old_check not in source:
    old_check = old_check.replace("and \n", "and\n")

if old_check in source:
    builder.write_text(source.replace(old_check, new_check, 1), encoding="utf-8")
elif new_check not in source:
    raise RuntimeError("Unsupported pioarduino cache check")

requested = env.GetProjectOption("custom_sdkconfig", "")
board = env.BoardConfig()
mcu = board.get("build.mcu", "esp32")
chip_variant = board.get("build.chip_variant", "").lower() or mcu

# PioArduino rebuilds libcxx.a but omits the matching linker flags from
# ESP-IDF components/cxx/CMakeLists.txt. The abort stubs only exist when
# exceptions are disabled. Never wrap a prebuilt or exception-enabled core.
if mcu == "esp32c3" and "CONFIG_COMPILER_CXX_EXCEPTIONS=n" in requested.split():
    wraps = """
        __register_frame_info_bases __register_frame_info __register_frame
        __register_frame_info_table_bases __register_frame_info_table __register_frame_table
        __deregister_frame_info_bases __deregister_frame_info
        _Unwind_Find_FDE _Unwind_GetGR _Unwind_GetCFA _Unwind_GetIP _Unwind_GetIPInfo
        _Unwind_GetRegionStart _Unwind_GetDataRelBase _Unwind_GetTextRelBase
        _Unwind_SetIP _Unwind_SetGR _Unwind_GetLanguageSpecificData _Unwind_FindEnclosingFunction
        _Unwind_Resume _Unwind_RaiseException _Unwind_DeleteException _Unwind_ForcedUnwind
        _Unwind_Resume_or_Rethrow _Unwind_Backtrace
        __cxa_call_unexpected __gxx_personality_v0 __cxa_throw __cxa_allocate_exception
    """.split()
    env.Append(LINKFLAGS=[f"-Wl,--wrap={name}" for name in wraps])

component_spec = importlib.util.spec_from_file_location(
    "crosspoint_pio_components", builder.with_name("component_manager.py")
)
components = importlib.util.module_from_spec(component_spec)
component_spec.loader.exec_module(components)
fingerprint_fn = getattr(components, "board_memory_fingerprint", None)
memory_fingerprint = fingerprint_fn(env, board) if fingerprint_fn else ""
cache_request = build_cache_request(
    requested,
    memory_fingerprint,
    [(name, env.GetProjectOption(name, "")) for name in COMPONENT_OPTIONS],
)
if mcu == "esp32c3" and requested.strip():
    # A change to the per-component flags must invalidate the Arduino archives.
    network = Path(env.subst("$PROJECT_DIR")) / "scripts/c3_network.cmake"
    cache_request += "\nc3_network=" + hashlib.sha256(network.read_bytes()).hexdigest()
    args = board.get("build.cmake_extra_args", "")
    board.update("build.cmake_extra_args", f'{args} -DCMAKE_PROJECT_INCLUDE="{network.as_posix()}"')
framework_libs = Path(platform.get_package_dir("framework-arduinoespressif32-libs"))
target_sdkconfig = framework_libs / chip_variant / "sdkconfig"
original_sdkconfig = framework_libs / chip_variant / "sdkconfig.orig"
request_file = framework_libs / chip_variant / "sdkconfig.crosspoint"

# PioArduino links the rebuilt IDF archives by name. Without an explicit
# dependency SCons can restore an ELF linked against the previous SDK.
if mcu == "esp32c3" and cache_request:
    # The platform renames program to firmware after pre-scripts run.
    env.Depends("$BUILD_DIR/firmware.elf", env.Value(cache_request))

rebuild = bool(requested.strip())
if original_sdkconfig.is_file():
    cached_request = (
        request_file.read_text(encoding="utf-8") if request_file.is_file() else ""
    )
    if cache_matches(cache_request, cached_request):
        rebuild = False
        marker = "# TASMOTA__" + hashlib.md5(
            (requested.strip() + mcu + memory_fingerprint).encode("utf-8")
        ).hexdigest()[:16]
        defaults = Path(env.subst("$PROJECT_DIR")) / "sdkconfig.defaults"
        lines = (
            defaults.read_text(encoding="utf-8").splitlines()
            if defaults.exists()
            else []
        )
        if not lines or lines[0] != marker:
            defaults.write_text(
                "\n".join([marker, *lines[1:]]) + "\n", encoding="utf-8"
            )
            print(f"Restored cached Arduino framework for {mcu}")
    elif requested.strip():
        # Recompile only this chip from its original template after config changes.
        original_sdkconfig.replace(target_sdkconfig)
    # With no custom request, retain .orig so upstream reinstalls prebuilt archives.

# git_branch.py keeps check-only flags out of the shared framework archives.
env["CRUST_FRAMEWORK_REBUILD"] = rebuild

constraints = env.GetProjectOption("custom_component_constraints", "").split()
if constraints:
    os.environ["IDF_COMPONENT_CONSTRAINTS"] = ";".join(constraints)
    # IDF checks constraints when solving, but can reuse a lock left by
    # an interrupted build. Pioarduino deletes this file on success.
    project = Path(env.subst("$PROJECT_DIR"))
    if rebuild and (project / ".dummy").is_dir():
        (project / "dependencies.lock").unlink(missing_ok=True)

if rebuild and not board.get("build.esp-idf.sdkconfig_path", ""):
    # Resolved Kconfig values override sdkconfig.defaults, even across SDK upgrades.
    # Only reset the generated file for this environment; explicit paths are user-owned.
    resolved = Path(env.subst("$PROJECT_DIR")) / f"sdkconfig.{env.subst('$PIOENV')}"
    if resolved.is_file() and "# Automatically generated file. DO NOT EDIT." in (
        resolved.read_text(encoding="utf-8").splitlines()[:5]
    ):
        resolved.unlink()
        print(f"Reset generated SDK configuration: {resolved.name}")

# Skeleton-only targets install their framework directory during the core build.
if request_file.parent.is_dir():
    request_file.write_text(cache_request + "\n", encoding="utf-8")
