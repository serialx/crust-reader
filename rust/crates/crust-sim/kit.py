"""Build the firmware drawing objects for the single-threaded X3 host."""
from pathlib import Path
import re
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
NATIVE = HERE / "native"
SOURCES = """
src/components/themes/BaseTheme.cpp
src/CrossPointSettings.cpp
src/CrossPointState.cpp
src/OpdsBrowserStores.cpp
lib/Serialization/PersistableStore.cpp
src/components/SimpleScreenPresentation.cpp
src/activities/boot_sleep/SleepRows.cpp
src/activities/boot_sleep/SleepDisplay.cpp
src/activities/boot_sleep/SleepFiles.cpp
src/sync/SyncOnSleep.cpp
src/SdCardFontSystem.cpp
rust/crates/crust-sim/native/folders.cpp
src/util/DictionaryRegistry.cpp
lib/LibraryIndex/LibraryCard.cpp
lib/FsHelpers/FsHelpers.cpp
src/util/BookPhysical.cpp
lib/I18n/I18n.cpp
freeink-sdk/libs/display/FreeInkDisplay/src/FreeInkDisplay.cpp
freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp
lib/GfxRenderer/GfxRenderer.cpp
lib/GfxRenderer/Bitmap.cpp
lib/hal/HalDisplay.cpp
src/components/ListLeaves.cpp
src/activities/home/FilesPhysical.cpp
src/ClippingStore.cpp
rust/crates/crust-sim/native/files.cpp
src/activities/settings/RustSettingsDrawing.cpp
src/components/PopupPresentation.cpp
src/util/ScreenshotBands.cpp
src/util/ScreenshotUtil.cpp
src/activities/settings/SettingsActivity.cpp
src/activities/util/DialogActivity.cpp
src/activities/util/FrontlightPanelActivity.cpp
src/activities/settings/AboutHardware.cpp
src/activities/settings/TextSettingsStorage.cpp
src/activities/settings/TextSettingsPreview.cpp
lib/Epub/Epub/PackagePlatform.cpp
lib/Epub/Epub/blocks/ImageBlock.cpp
lib/Epub/Epub/Paragraph.cpp
lib/Epub/Epub/hyphenation/Hyphenator.cpp
lib/hal/HalClock.cpp
lib/hal/AssetMemory.cpp
src/activities/reader/DefinitionBand.cpp
src/activities/reader/SelectionIo.cpp
rust/crates/crust-sim/native/updates.cpp
src/components/StatusPreviewBands.cpp
lib/MiniBidi/RustBidi.cpp
src/activities/reader/RustReaderDrawing.cpp
src/activities/reader/ReaderIconData.cpp
src/MappedInputManager.cpp
src/components/MenuPresentation.cpp
lib/GfxRenderer/PreparedScreenText.cpp
rust/crates/crust-sim/native/resources.cpp
src/activities/reader/RustEpubResources.cpp
rust/crates/crust-sim/native/facts.cpp
src/activities/boot_sleep/StartupResources.cpp
src/components/UITheme.cpp
src/components/UIThemeTokens.cpp
rust/crates/crust-sim/native/drawing.cpp
rust/crates/crust-sim/native/panel.cpp
src/activities/RustActivityAdapter.cpp
src/FontShaping.cpp
rust/crates/crust-sim/native/shape_flash.cpp
lib/Xtc/Xtc/RustXtcParser.cpp
lib/Xtc/Xtc.cpp
src/activities/reader/KOReaderUiActivity.cpp
src/activities/reader/XtcPhysical.cpp
""".split()


# The resource units also define unrelated reader, book and network entry
# points. Keep those private to the kit. Rust still lands on a named stop.
PRIVATE = """
xp_assets_platform_realloc
xp_credential_lock xp_credential_loaded xp_credential_encoded xp_strings_init xp_strings_drop xp_strings_clear
xp_strings_grow xp_strings_move xp_strings_erase xp_strings_at xp_strings_assign
xp_qr_bitmap_failure xp_qr_scratch_failure
xp_panel_toggle xp_panel_brightness xp_panel_warmth xp_panel_has_warmth
xp_panel_set_warmth xp_panel_promote xp_panel_log
XP_HEADER_ICONS freeink_x3_abandon_band xp_native_definition_band_begin
xp_native_restore_navigation xp_settings_calibrate xp_settings_clear xp_settings_disconnect
xp_settings_prepare_restart xp_settings_restart xp_settings_wifi_active sampleReaderChildTheme xp_boot_failed xp_boot_forget
xp_boot_panic xp_end_delete xp_end_error xp_end_forget xp_end_insert xp_end_keys xp_end_labels xp_end_lock
xp_end_name xp_end_new xp_end_release xp_end_reserve xp_end_rows xp_end_search xp_end_source xp_end_target
xp_end_unlock xp_home_cache xp_home_close xp_home_epub xp_home_index xp_home_is_open
xp_home_read xp_home_release_parser xp_home_seek xp_home_size xp_home_xtc
xp_native_button_home xp_native_font_diagnostic
xp_native_header_clock xp_native_pending_baseline
xp_native_prepared_lines xp_native_prepared_reserve xp_native_reader_white
xp_native_shape_log xp_native_toolbar_prepare
xp_xtc_panel xp_xtc_read_prefix xp_reader_rect
xp_xtc_image_exists xp_xtc_image_open_source xp_xtc_image_open_output xp_xtc_image_available xp_xtc_image_read xp_xtc_image_write
xp_prepare_join_network
xp_store_mkdir xp_store_log xp_store_acquire xp_store_release xp_store_exists xp_store_read xp_store_write xp_store_init xp_store_destroy
""".split()
TO_KIT = """
xp_native_sleep_capture xp_native_sleep_unpublish
xp_home_parser xp_xtc_footer xp_panel_has_touch
xp_native_shape_can_map xp_native_shape_map xp_native_shape_unmap
xp_native_page_jpeg xp_native_page_jpeg_log
xp_assets_platform_alloc xp_assets_platform_free
xp_native_page_image_file xp_native_page_image_write xp_native_page_image_log xp_native_page_image_codec_log
xp_native_replay_publish xp_reader_battery xp_reader_charging xp_reader_format_clock xp_reader_shared_back xp_reader_status_offset
xp_strings_read xp_state_record xp_state_save_begin xp_state_save_end
xp_native_screen_replace_pending xp_native_source_forget
xp_native_splash_adopt fiFontMalloc fiFontFree
xp_dialog_log xp_panel_orientation xp_native_font_cache_diagnostic
xp_native_sleep_displayed xp_settings_hardware xp_settings_sd_usage xp_settings_save_begin xp_settings_save_end xp_native_simple_current
xp_native_front_order xp_settings_shell_metrics xp_native_screen_mark xp_native_screen_keep
xp_settings_facts xp_settings_option xp_settings_active_font xp_settings_font_bound xp_settings_languages
xp_native_dictionary_recording
xp_native_dictionary_record_begin xp_native_dictionary_record_end xp_reader_popup_index
xp_native_preview_hints xp_native_preview_sample xp_native_bidi_acquire xp_native_bidi_release xp_native_button_back xp_native_button_confirm xp_native_button_latches xp_native_button_layout
xp_native_button_haptic xp_native_button_duration xp_native_button_power_bound xp_native_button_probe xp_native_header_clip xp_native_header_facts
xp_native_header_hit xp_native_list_scope_begin xp_native_list_scope_end xp_native_list_status
xp_native_list_style xp_native_menu_forget xp_native_prepared_current
xp_native_prepared_open xp_native_prepared_close xp_native_recorded_source
xp_native_shape_lock xp_native_render_target xp_native_source_publish xp_native_splash_logo xp_native_splash_publish
xp_native_uc8179_resident_bands xp_native_x4_resident_bands xp_reader_view
""".split()
FROM_KIT = ["xp_sd_fonts_begin","xp_sd_bind_ui","xp_font_registry_init", "xp_font_registry_update", "xp_hal_display_begin", "xp_hal_display_refresh"]


def compile_object(cxx, source, out):
    obj = out / (source.stem + ".o")
    dep = obj.with_suffix(".d")
    recipe = obj.with_suffix(".cmd")
    command = [*cxx, "-MMD", "-MF", dep, "-c", source, "-o", obj]
    key = shlex.join(map(str, command))
    if obj.exists() and dep.exists() and recipe.exists() and recipe.read_text() == key:
        inputs = shlex.split(dep.read_text().replace("\\\n", " ").split(":", 1)[1])
        stamp = obj.stat().st_mtime_ns
        if all(Path(p).exists() and Path(p).stat().st_mtime_ns <= stamp for p in inputs):
            return obj
    recipe.unlink(missing_ok=True)
    subprocess.run(command, check=True)
    recipe.write_text(key)
    return obj


def board_flags(*generated):
    # The boot label is part of the oracle pixels.
    oracle = (ROOT / "platformio.ini").read_text().split("[env:ui_oracle]\n")[1].split("\n[")[0]
    version = re.search(r'-DCROSSPOINT_VERSION=\\"([^"]+)\\"', oracle)[1]
    dirs = [NATIVE / "include", *generated, ROOT / "src", ROOT / "lib"]
    for path in ["lib/*/include", "lib/*/src", "lib/*", "rust/crates/*/include", "freeink-sdk/libs/*/*/include"]:
        dirs.extend(sorted(p for p in ROOT.glob(path) if p.is_dir()))
    cxx = ["clang++", "-std=c++20", "-Os", "-fno-exceptions", "-DARDUINO", "-DENABLE_SERIAL_LOG", "-DLOG_LEVEL=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
           "-DFREEINK_DEVICE_X4=1", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_UC8253_RESIDENT_ONLY=1",
           "-DFREEINK_BAND_ONLY=1", "-DXP_SD_FONT_CATALOG", "-DEINK_DISPLAY_SINGLE_BUFFER_MODE",
           "-DCROSSPOINT_PACKED_BUILTIN_FONTS", f'-DCROSSPOINT_VERSION="{version}"',
           *(f"-I{p}" for p in dirs)]
    cxx.extend(f"-D{k}=kit_{k}" for k in sorted(PRIVATE + TO_KIT + FROM_KIT))
    return cxx


def protection_index(cxx, out):
    # Only the file loan is used here. The rest of ProtectionHal.cpp
    # needs the device package parser, WolfsslCrypto and cache manager.
    source = (ROOT / "lib/Epub/ProtectionHal.cpp").read_text()
    # Keep both size and alignment checks on the inline file slot.
    start = source.index("static_assert(sizeof(HalFile)")
    end = source.index('\nextern "C" bool xp_content_open(', start)
    body = ('#include <HalStorage.h>\n#include <Epub/ReaderProtection.h>\n'
            'namespace freeink::content {\nnamespace {\n' + source[start:end] + '}\n')
    path = out / "ReaderProtectionIndex.cpp"
    if not path.exists() or path.read_text() != body:
        path.write_text(body)
    return compile_object(cxx, path, out)


def build(out, keys, build_dir):
    fonts = out / "packed"
    script = ROOT / "lib/EpdFont/scripts/share_builtin_tables.py"
    subprocess.run([sys.executable, script, ROOT / "lib/EpdFont/builtinFonts", fonts], check=True)
    cxx = board_flags(fonts, keys)
    font = ROOT / "freeink-sdk/libs/font/FreeInkFont"
    allocator = compile_object(["clang", "-Os", f"-I{font}/include", "-DfiFontMalloc=kit_fiFontMalloc",
                                "-DfiFontFree=kit_fiFontFree"], font / "src/FontAlloc.c", out)
    jpeg = Path((build_dir / "image_probe/jpegdec-source.txt").read_text().strip())
    flags = [*cxx, f"-I{jpeg}", "-DNO_SIMD", "-include", NATIVE / "include/JpegScalar.h"]
    objects = [allocator, protection_index(cxx, out),
               compile_object([*cxx, "-DFLASH_BLOB_CACHE_EXTERNAL_BACKEND"], ROOT / "lib/EpdFont/FlashBlobCache.cpp", out),
               compile_object(flags, jpeg / "JPEGDEC.cpp", out),
               compile_object(flags, ROOT / "lib/Epub/Epub/converters/JpegToFramebufferConverter.cpp", out)]
    return objects + [compile_object(cxx, ROOT / path, out) for path in SOURCES]


def traces(arch):
    """Trace integer/pointer ABI entries, including the indirect result register.
    Preserve the stack arguments by tail-jumping to the unmodified implementation.
    """
    for name in TO_KIT + FROM_KIT:
        entry, target = (name, "kit_" + name) if name in TO_KIT else ("kit_" + name, name)
        label = "L_trace_" + name
        yield f'.cstring\n{label}: .asciz "call {name}"\n.text\n.p2align 2\n.globl _{entry}\n_{entry}:'
        if arch == "arm64":
            yield "sub sp, sp, #80"
            for i in range(0, 10, 2):
                yield f"stp x{i}, x{i+1 if i < 8 else 30}, [sp, #{8*i}]"
            yield f"adrp x0, {label}@PAGE\nadd x0, x0, {label}@PAGEOFF\nbl _puts"
            for i in range(0, 10, 2):
                yield f"ldp x{i}, x{i+1 if i < 8 else 30}, [sp, #{8*i}]"
            yield f"add sp, sp, #80\nb _{target}"
        elif arch == "x86_64":
            regs = ["rax", "rdi", "rsi", "rdx", "rcx", "r8", "r9"]
            for r in regs:
                yield "pushq %" + r
            yield f"leaq {label}(%rip), %rdi\ncallq _puts"
            for r in reversed(regs):
                yield "popq %" + r
            yield f"jmp _{target}"
        else:
            raise ValueError(arch)
