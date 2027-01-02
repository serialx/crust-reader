"""Compile application and drawing code against the Rust guest ABI.

Stage only the translation units and headers in this build. The product's
translation units and their line numbers are inputs to its binary identity.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import os
import re
import shutil
import subprocess
import sys

from profiles import BOARDS

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = Path(os.getenv("CRUST_NATIVE", HERE.parent / "target/native"))
VIEW = OUT / "guest"
JPEG = OUT / "JPEGDEC"

GUEST = """
src/*.cpp src/activities/*.cpp src/activities/library/*.cpp
src/activities/reader/*.cpp src/activities/util/*.cpp src/activities/settings/UpdateCanvas.cpp src/activities/settings/UpdateStorage.cpp
src/activities/settings/SettingsUiAbi.cpp src/components/**/*.cpp src/util/BookmarkUtil.cpp
src/util/NothrowAllocation.cpp src/util/ButtonNavigator.cpp src/util/StringUtils.cpp
src/sync/SyncEngine.cpp src/vocabulary/VocabularyStore.cpp src/util/Dict*.cpp
src/util/PluginEventIo.cpp src/activities/network/NetworkModeAssets.cpp
src/network/WebPages.cpp src/network/WebPhysical.cpp src/network/TransferRadio.cpp
lib/HttpHeader/HttpText.cpp lib/Memory/*.cpp lib/Epub/Epub.cpp lib/Epub/BookKey.cpp lib/Epub/ProtectionHal.cpp src/sync/BookmarkSync.cpp
src/activities/plugins/PluginPhysical.cpp lib/*ToBmpConverter/*.cpp lib/ImageOps/src/*.cpp
lib/miniz/src/InflateStream.cpp lib/GfxRenderer/*.cpp lib/EpdFont/*.cpp lib/LibraryIndex/*.cpp
lib/hal/WebStorage.cpp lib/hal/SdFontPhysical.cpp lib/Epub/Epub/**/*.cpp
lib/KOReaderSync/KOReaderCredentialStore.cpp
lib/BlePageTurner/src/Runtime.cpp lib/Serialization/*.cpp lib/ZipFile/*.cpp
""".split()

# Bind guest expressions to the new platform at build time. No Arduino,
# FreeRTOS or ESP-IDF header or library is in the guest search path.
PLATFORM = re.compile(
    r'^\s*#\s*include\s*[<"](?:Arduino|Print|WString|common/FsApiConstants|freertos/\w+|'
    r'Logging|driver/gpio|esp_\w+|sdkconfig|SPI|WiFi|mbedtls/base64|InputManager|'
    r'BatteryMonitor|Imu|Rtc|FrontlightManager|EInkDisplay|MemoryManager|miniz)\.h[>"].*$', re.M)
CALLS = {
    "esp_read_mac(out.mac, ESP_MAC_WIFI_STA)": "board_mac(out.mac)",
    "esp_wifi_stop()": "board_disconnect(true)", "esp_fill_random(": "board_fill_random(", "esp_random()": "board_random()",
    "WiFi.disconnect(false)": "board_disconnect(false)",
    "freeink::MemoryManager::instance()": "guestCaches()",
    "xSemaphoreCreateRecursiveMutexStatic(": "board_recursive(",
    "xSemaphoreTakeRecursive(": "board_lock_take(", "xSemaphoreGiveRecursive(": "board_lock_give(",
    "vSemaphoreDelete(": "board_lock_drop(",
    "ESP.getFreeHeap()": "heap_caps_get_free_size(0)",
    "ESP.getMaxAllocHeap()": "heap_caps_get_largest_free_block(0)",
    "ESP.restart()": "board_restart()",
    "ESP.getChipModel()": '"ESP32-C3"', "ESP.getChipRevision()": "3",
    "ESP.getFlashChipSize()": "(16U << 20)",
    "esp_efuse_mac_get_default(": "board_mac(",
    "esp_read_mac(out, ESP_MAC_WIFI_STA)": "board_mac(out)",
    "WiFi.status() == WL_CONNECTED": "board_connected()",
    "WiFi.localIP() != IPAddress(0, 0, 0, 0)": "board_has_address()",
    "WiFi.getMode() != WIFI_MODE_NULL": "board_wifi_active()",
    "WiFi.setSleep(false)": "board_wifi_awake()",
    "WiFi.disconnect(off != 0)": "board_disconnect(off != 0)",
    "vTaskDelay(": "board_delay(", "millis()": "board_millis()",
    "taskENTER_CRITICAL(": "board_enter(", "taskEXIT_CRITICAL(": "board_leave(",
    "portMUX_TYPE": "BoardGuard", "portMUX_INITIALIZER_UNLOCKED": "{}",
    "StaticSemaphore_t": "BoardLock", "SemaphoreHandle_t": "BoardLockHandle",
    "xSemaphoreCreateMutexStatic(": "board_lock_init(",
    "xSemaphoreTake(": "board_lock_take(", "xSemaphoreGive(": "board_lock_give(",
    "portMAX_DELAY": "UINT32_MAX", "pdTRUE": "true",
    "mbedtls_base64_": "board_base64_", "String": "GuestText",
}


def section(source, start, end):
    begin = source.index(start)
    return source[begin:source.index(end, begin)]


def preview_light(source):
    """Keep the product's wake policy, including the switch's settings writes."""
    return ("#if FREEINK_MCU_S3\n" +
            section(source, "static void applySlideSwitchAtWake()", "// Returns instead of rebooting") +
            "static void restorePreviewLight(bool isSilentReboot, bool silentRebootLightOn) {\n" +
            section(source, "  const bool restoreLightOn =", '  LOG_DBG("MAIN", "Starting') +
            "  applySlideSwitchAtWake();\n}\n#endif\n")


def translate(path, source, *, preview=False):
    if path.name == "UsbPhysical.cpp":
        # Reuse the guest layout and paint callbacks. The Rust disk owner
        # exports the five mode calls directly and hands off before reset.
        source = source.replace(section(source, "bool xp_usb_begin()", "bool xp_usb_prepare_restart()"), "")
        source = source.replace("return prepareStorageHandoffRestart();", "return true;")
        source = source.replace("finishStorageHandoffRestart();", "board_delay(50); board_restart();")
    if path.name == "Txt.cpp":
        source = source.replace("getFileNameWithoutExtension(filepath)", "getFileNameWithoutExtension(std::string_view(filepath))")
    if path.name == "MappedInputManager.h":
        source = '#include <BoardConfig.h>\n' + source
    if path.name == "BoardConfig.h":
        source = source.replace('#include "MetalioEInk4Board.h"', '')
        source = source.replace(section(source, "#if FREEINK_DEVICE_STICKY\ninline HardwareSerial", "// Physical device family"), "")
        # Board facts, not the SDK's GPIO functions.
        source = source.replace(section(source, "inline void holdPowerRails();", "inline bool usesSsd1677BandPath"), "")
        source = source.replace(section(source, "inline bool latchConflictsWithBus", "inline bool hasMic"), "")
    elif path.name == "main.cpp":
        # Keep the shared drawing resources and the existing XpAppRuntime
        # callbacks. Startup, scheduler and sleep belong to the board crate.
        source = (source[:source.index("// Definitions for SilentRestart")] +
                  section(source, "namespace pageturner {", "#if !FREEINK_BAND_ONLY") +
                  section(source, '#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3\nextern "C" bool xp_screen_restore', 'class SleepNetwork') +
                  section(source, "#if FREEINK_DEVICE_PICCO\n// Charge strip", "enum class SleepPhase") +
                  '#include "Sleep.h"\n' +
                  section(source, "namespace {\nvoid mappedSnapshot", "uint8_t serviceConsole") +
                  '#include "Console.h"\n' +
                  section(source, "uint8_t serviceConsole", "const XpAppRuntime& appRuntime()") +
                  section(source, "const XpAppRuntime& appRuntime()", "      .ble_restart =") +
                  '      .ble_restart = board_ble_restart, .sleep_enter = board_sleep,\n' +
                  section(source, "      .diagnostic =", "void setup()") +
                  preview_light(source) +
                  '#include "Application.h"\n')
        source = source.replace('if (!(Serial || FREEINK_LOG_TRANSPORT == FREEINK_LOG_TRANSPORT_ROM_PRINTF)) return;', '')
        source = source.replace(section(source, "    if (logSerial.available() <= 0)", "#endif"),
                                "    if (!board_screenshot_requested()) return 0;\n")
        source = source.replace("SET_LOOP_TASK_STACK_SIZE(24 * 1024)", "")
        source = source.replace("freeink::applyXteinkDisplayController()", "board_probe_panel()")
        source = source.replace('BatteryMonitor::loadDesignCapacity()', 'board_capacity()')
        source = source.replace('#include <XteinkDetect.h>', '').replace('#include "platform/UsbSerialJtagHandoff.h"', '')
    elif path.name == "UiOracleEntry.cpp":
        # Boot may still own the display when the test-only frontlight
        # waits for Home. Process pending app events while it settles.
        source = source.replace("        delay(1);", "        activityManager.loop();")
    elif path.name == "UpdateStorage.cpp":
        # Keep the card loans. Firmware installation and connectivity are
        # separate services with no SDK or OTA headers in the guest.
        source = ('#include <HalStorage.h>\n#include "UpdateCanvas.h"\n#include "util/BookCacheUtils.h"\n'
                  '#include "CrossPointSettings.h"\n#include "FontManifestReader.h"\n'
                  'extern "C" {\n' + section(source, "void xp_update_check", "uint32_t xp_update_partition") +
                  source[source.index("bool xp_update_cache_open"):])
    elif path.name == "SerialControl.cpp":
        source = '#include "Console.h"\n' + source
        source = source.replace("RTC_NOINIT_ATTR uint32_t sleepGuard;", "uint32_t sleepGuard;")
        source = source.replace("controlRequested.load()", "board_requested()")
        source = source.replace("controlCompleted.load()", "board_completed()")
    elif path.name == "BookmarkSync.cpp":
        source = source.replace("#include <mbedtls/sha256.h>", "").replace(
            "mbedtls_sha256(xpath.data, xpath.len, digest, 0) != 0", "!board_sha256(xpath.data, xpath.len, digest)")
    elif path.name == "ProtectionHal.cpp":
        # The owned key and file loans are guest types. Block ciphers belong to Rust.
        source = source[:source.index("namespace {\nvoid reclaimContentCaches()")] + "}\n"
        source = source.replace("#include <WolfsslCrypto.h>", "")
        source = source.replace(section(source, 'extern "C" bool xp_content_decrypt(', 'extern "C" void xp_content_failure('), "")
    elif path.name == "BookKey.cpp":
        source = re.sub(r"#include <(wolfssl/.*|DeviceSecret.h)>", "", source)
        source = source.replace(section(source, "// wolfSSL", "struct Context"), "")
        source = source.replace("std::optional<AesGcm> gcm;", "")
        source = source.replace("wc_Sha256Hash(input, size, out) == 0", "board_sha256(input, size, out)")
        source = source.replace(section(source, "            auto& ctx = *static_cast<Context*>(opaque);", "          },"),
                                "            return board_wrap(call);\n")
        source = source.replace(section(source, "bool write(const std::string&", "struct ReaderContext"), "")
        source = source.replace("context{this->path, {}, {}, {}}", "context{this->path, {}, {}}")
    elif path.name == "WebPhysical.cpp":
        # Keep the application-owned settings, manifest storage, font registry
        # and identity expressions. The board owns sockets and cryptography.
        source = (section(source, "#include <BoardConfig.h>", "#include <MD5Builder.h>") +
                  '#include <VectorFontSupport.h>\n#include <xp_web_physical.h>\n' +
                  section(source, '#include "CrossPointSettings.h"', '#include "util/PluginHttp.h"') +
                  section(source, "namespace {", "XpWebText span(const String&") +
                  section(source, "XpWebText view(", "std::string copy(") +
                  '}\nextern "C" {\n' +
                  section(source, "bool xp_web_show_hidden(", "void xp_web_sha1(") +
                  section(source, "XpWebText xp_web_version(", "int32_t xp_web_rssi(") +
                  section(source, "bool xp_web_vectors(", "bool xp_web_sha256(") +
                  section(source, "const XpLoadedFonts* xp_web_font_registry(", "bool xp_web_file_digest(") +
                  section(source, "void xp_web_fetch_directory(", "XpWebFetchResult xp_web_fetch_run(") +
                  '}\n')
    elif path.name == "TransferRadio.cpp":
        source = ('#include <BoardConfig.h>\n#include "SdCardFontSystem.h"\nextern "C" {\n' +
                  source[source.index("bool xp_web_usb_supported("):])
    elif path.name == "PluginPhysical.cpp":
        source = re.sub(r"#include <(MD5Builder|SecureHttpClient).h>", "", source)
        source = source.replace(section(source, "    .radio_off =", "    .open ="), "    .radio_off = [] { board_disconnect(true); },\n")
        source = source.replace(section(source, "    .md5 =", "    .family ="),
                                "    .md5 = board_md5_hex, .session = board_client_open, .close_session = board_client_close,\n")
    elif path.name == "KOReaderCredentialStore.cpp":
        source = source.replace("#include <MD5Builder.h>", "").replace("#include <base64.h>", "")
        source = source.replace(section(source, "std::string View::getMd5Password()", "std::string View::getBaseUrl()"), "")
    elif path.name == "HttpTransfer.h":
        source = source.replace("#include <SecureHttpClient.h>", "").replace(
            "alignas(freeink::SecureHttpClient) std::byte bytes[sizeof(freeink::SecureHttpClient)];", "void* session;")
    elif path.name == "ActivityManager.h":
        source = source.replace(section(source, "  // Task to render", "  XpAppCompatibility"), "")
    elif path.name == "ActivityManager.cpp":
        source = (source[:source.index("static portMUX_TYPE")] +
                  section(source, "namespace {", "ActivityManager::ActivityManager") +
                  section(source, "void ActivityManager::begin", "#if defined(configNUM_CORES)") +
                  "}\n" + section(source, "void ActivityManager::loop()", "void ActivityManager::requestUpdateAndWait()"))
    elif path.name == "HalGPIO.h":
        source = source.replace("  InputManager inputMgr;", "").replace(
            "inputMgr.isPowerButtonPhysicallyPressed()", "board_power_pressed()")
    elif path.name in ("HalTiltSensor.h", "HalClock.h"):
        source = source.replace("  mutable Rtc _sdkRtc;", "").replace("  mutable Imu _sdkImu;", "")
    elif path.name == "HalHaptics.h" and preview:
        source = source.replace("#include <HapticManager.h>", 'extern "C" bool board_haptic(uint8_t, uint8_t);')
        source = source.replace(section(source, "    auto& motor =", "    return true;"),
                                "    return board_haptic(static_cast<uint8_t>(op), value);\n").replace("    return true;\n  }\n#endif", "  }\n#endif", 1)
    elif path.name == "HalFrontlight.h" and preview:
        source = '#include <BoardConfig.h>\nextern "C" bool board_light(uint8_t, uint8_t, uint8_t);\n' + source
        source = source.replace("FrontlightManager manager;", "bool available = false; uint8_t warmthValue = 0;")
        source = source.replace("manager.present()", "available").replace("manager.hasColorTemperature()", "available && !BoardConfig::isPaperMono()")
        source = source.replace("manager.setBrightness(brightness)", "if (available) board_light(1, brightness, warmthValue)")
        source = source.replace("manager.setColorTemperature(warmth)", "warmthValue = warmth; writeOutput(xp_hal_light_output(&state))")
        source = source.replace("manager.colorTemperature()", "warmthValue")
    elif path.name == "HalFrontlight.h":
        source = source.replace("FrontlightManager manager;", "uint8_t warmthValue = 0;")
        source = source.replace("manager.present()", "false").replace("manager.hasColorTemperature()", "false")
        source = source.replace("manager.setBrightness(brightness)", "(void)brightness")
        source = source.replace("manager.setColorTemperature(warmth)", "warmthValue = warmth")
        source = source.replace("manager.colorTemperature()", "warmthValue")
    elif path.name == "HalDisplay.h":
        source = source.replace("#include <EInkDisplay.h>", '#include "Panel.h"').replace("EInkDisplay", "Panel")
        if preview:
            # Buffered targets use the fitted panel geometry. The C3 reserves
            # the maximum band dimensions across its two supported displays.
            source = source.replace("Panel::DISPLAY_WIDTH", "BoardConfig::DEFAULT_DEVICE.displayWidth")
            source = source.replace("Panel::DISPLAY_HEIGHT", "BoardConfig::DEFAULT_DEVICE.displayHeight")
    elif path.name == "HalStorage.h":
        source = source.replace("  SemaphoreHandle_t storageMutex = nullptr;", "")
    source = PLATFORM.sub("", source).replace("logSerial.", "console.").replace(", logSerial,", ", console,").replace("(logSerial,", "(console,")
    source = re.sub(r'\bdelay\(', 'board_delay(', source)
    source = re.sub(r'\brandom\(', 'board_random_below(', source)
    source = re.sub(r'\bARDUINO\b', 'CRUST_DEVICE', source)
    for old, new in CALLS.items():
        if old == "String":
            source = re.sub(r'\bString\b', new, source)
        else:
            source = source.replace(old, new)
    return source


def stage(path):
    target = VIEW / path.relative_to(ROOT)
    if not target.exists() or max(path.stat().st_mtime_ns, Path(__file__).stat().st_mtime_ns) > target.stat().st_mtime_ns:
        target.parent.mkdir(parents=True, exist_ok=True)
        data = translate(path, path.read_text(), preview=OUT.name in BOARDS)
        if not target.is_file() or target.read_text() != data:
            target.write_text(data)
    return target


def decoder():
    # The product's grayscale MCU output and progressive subsampling are
    # cache inputs. Use the patched scalar codec behind xp-core's image port.
    if not JPEG.exists():
        source = Path.home() / "pio-slots/crust-offline-kit/libdeps/default/JPEGDEC"
        tmp = JPEG.with_suffix(".tmp")
        shutil.copytree(source, tmp, ignore=shutil.ignore_patterns(".git"), dirs_exist_ok=True)
        for patch in sorted((ROOT / "scripts/jpegdec_patches").glob("*.patch")):
            opts = dict(cwd=tmp, env=dict(os.environ, GIT_CEILING_DIRECTORIES=str(OUT)))
            if subprocess.run(["git", "apply", "--check", "--reverse", patch],
                              stderr=subprocess.DEVNULL, **opts).returncode:
                subprocess.run(["git", "apply", patch], check=True, **opts)
        tmp.rename(JPEG)
    return JPEG / "src/JPEGDEC.cpp"


def compile_guest(keys, profile, prefix, arch, version):
    import kit
    fonts = OUT / "packed"
    script = ROOT / "lib/EpdFont/scripts/share_builtin_tables.py"
    inputs = ROOT / "lib/EpdFont/builtinFonts"
    packed = fonts / "BuiltinFontsShared.generated.h"
    if not packed.exists() or any(p.stat().st_mtime_ns > packed.stat().st_mtime_ns
                                  for p in [script, *inputs.rglob("*.h")]):
        subprocess.run([sys.executable, script, inputs, fonts], check=True)

    if profile in BOARDS:
        CALLS["ESP.getChipRevision()"] = "board_chip_revision()"
        CALLS["ESP.getChipModel()"] = '"ESP32-' + BOARDS[profile].chip[5:].upper() + '"'
    paths = [ROOT / p for p in kit.SOURCES if not p.startswith(("rust/", "freeink-sdk/libs/display/"))
             and p not in {"lib/hal/HalDisplay.cpp", "lib/hal/HalClock.cpp"}]
    for pattern in GUEST:
        paths.extend(sorted(ROOT.glob(pattern)))

    if profile in BOARDS and BOARDS[profile].device not in {"STICKY", "ONEPAGE"}:
        paths.append(ROOT / "src/activities/network/UsbPhysical.cpp")
    if profile == "ui_oracle":
        paths.append(ROOT / "test/ui_screens/firmware/UiOracleEntry.cpp")
        paths.append(ROOT / "test/ui_updates/UiUpdateOracle.cpp")
    if profile == "device_control":
        paths.append(ROOT / "src/util/SerialControl.cpp")
    for pattern in ("src/**/*.h", "src/**/*.inc", "rust/crates/*/include/*.h", "lib/**/*.inc", "lib/**/*.h", "test/ui_screens/firmware/*.h",
                    "freeink-sdk/libs/hardware/BoardConfig/include/*.h"):
        for path in ROOT.glob(pattern):
            if "builtinFonts" not in path.parts and "vendor" not in path.parts and not ("html" in path.parts and path.name.endswith(".generated.h")):
                if profile in BOARDS and path.name in ("I18nKeys.h", "I18nStrings.h"):
                    continue
                stage(path)
    if profile in BOARDS:
        # A previous product build can leave a different board's stripped
        # enum beside I18n.h. Quoted includes search that directory first.
        for name in ("I18nKeys.h", "I18nStrings.h"):
            header = VIEW / "lib/I18n" / name
            data = (keys / name).read_bytes()
            if not header.exists() or header.read_bytes() != data:
                header.write_bytes(data)
    subprocess.run([Path.home() / "pio-slots/slot-hybrid/penv/bin/python3",
                    "scripts/build_html.py", "--output-root", VIEW],
                   cwd=ROOT, stdout=subprocess.DEVNULL, check=True)
    if profile in BOARDS:
        paths = [p for p in paths if p.name != "BookFontSystem.cpp"
                 and not p.match("**/Epub/converters/PortraitImage*.cpp")]
    staged = [stage(p) for p in dict.fromkeys(paths)]
    staged += [p for p in sorted(HERE.glob("*.cpp"))
               if p.name != "ClientProbe.cpp" or profile in ("client_probe", "client_loopback")]
    staged.append(decoder())
    flags = [f"-I{VIEW}/lib/BlePageTurner/src", f"-I{HERE}/include", f"-I{JPEG}/src", "-DNO_SIMD", "-DCRUST_DEVICE", "-D__MCUXPRESSO"]
    # FlashBlobCache.cpp only maps shaping data on boards without PSRAM.
    if profile not in BOARDS:
        flags.append("-DFLASH_BLOB_CACHE_EXTERNAL_BACKEND")
    flags += ["-include", "Guest.h"]
    if profile in BOARDS:
        flags.extend(BOARDS[profile].guest_flags())
        if BOARDS[profile].chip == "esp32s3":
            staged.extend(sorted((ROOT / "lib/ImageOps/src/arch/esp32s3").glob("*.S")))
        # Keep the same rasterizer as the product for the glyph cache and
        # 2-bit coverage. The source and allocation callbacks belong to Rust.
        font = ROOT / "freeink-sdk/libs/font/FreeInkFont"
        flags += [f"-I{font}/third_party/freetype/include",
                  "-DFREEINK_FONT_ENABLE_AUTOHINT=1", "-DFREEINK_FONT_ENABLE_CFF=1"]
        staged.append(stage(ROOT / "lib/hal/VectorFontPhysical.cpp"))
        staged.append(stage(ROOT / "lib/Txt/Txt.cpp"))
        staged.extend(font / "src" / name for name in ("FtFont.cpp", "Gpos.cpp", "Gsub.cpp"))
        staged.extend(sorted((font / "src/freetype").glob("*.c")))
    for flag in kit.board_flags(fonts, keys):
        if profile in BOARDS and flag.startswith(("-DFREEINK_", "-DCONFIG_IDF_TARGET_")):
            continue
        if flag.startswith("-D") and "=kit_" not in flag and flag != "-DARDUINO":
            if flag.startswith("-DCROSSPOINT_VERSION") and version:
                flag = f'-DCROSSPOINT_VERSION="{version}"'
            flags.append(flag.replace("-DLOG_LEVEL=1", "-DLOG_LEVEL=2"))
        if flag.startswith("-I") and flag != f"-I{kit.NATIVE}/include":
            directory = Path(flag[2:])
            mapped = VIEW / directory.relative_to(ROOT)
            if mapped.exists():
                flags.append(f"-I{mapped}")
            flags.append(flag)
    if profile == "ui_oracle":
        flags += ["-DCROSSPOINT_UI_ORACLE=1", "-DCROSSPOINT_UPDATE_UI_ORACLE=1", "-include", str(VIEW / "test/ui_screens/firmware/UiOracleOverride.h")]
    if profile == "device_control":
        flags += ["-DENABLE_SERIAL_CONTROL"]
    # GCC records the resolved header directory in DWARF. The application
    # descriptor contains the ELF digest, including those debug sections.
    toolchain = Path(prefix).parent.parent.resolve()
    arch = [*arch, f"-fdebug-prefix-map={toolchain}=/crust-toolchain"]
    cxx = [prefix + "g++", *arch, f"-ffile-prefix-map={ROOT}=/crust", "-fno-rtti", "-std=gnu++20", "-Os", "-ffunction-sections",
           "-fdata-sections", "-fno-exceptions", "-fmax-errors=6", "-fstack-protector", *flags]

    def compile_one(source):
        directory = OUT / "obj" / source.parent.relative_to(ROOT)
        directory.mkdir(parents=True, exist_ok=True)
        compiler = cxx + (["-g"] if source.name in ("UITheme.cpp", "CrossPointSettings.cpp") else [])
        if source.suffix == ".S":
            compiler = [prefix + "gcc", *arch, "-DCONFIG_IDF_TARGET_ESP32S3=1",
                        f"-I{ROOT}/lib/ImageOps/include"]
        if source.suffix == ".c":
            compiler = [prefix + "gcc", *arch, "-Os", "-ffunction-sections", "-fdata-sections",
                        "-DFREEINK_FONT_ENABLE_AUTOHINT=1", "-DFREEINK_FONT_ENABLE_CFF=1",
                        f"-I{font}/third_party/freetype/include"]
        try:
            return kit.compile_object(compiler, source, directory)
        except subprocess.CalledProcessError:
            return None

    with ThreadPoolExecutor(3) as pool:
        objects = list(pool.map(compile_one, staged))
    if None in objects:
        sys.exit(f"{objects.count(None)} of {len(objects)} guest units failed")
    return objects
