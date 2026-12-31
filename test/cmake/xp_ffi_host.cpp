#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <new>
#ifdef XP_CHAPTER_SINK_FAULT_INJECTION
#include <unordered_map>
static std::unordered_map<void*, size_t> liveSizes;
extern "C" size_t xp_test_live_blocks_at_least(size_t bytes) {
  size_t count = 0;
  for (const auto& entry : liveSizes) count += entry.second >= bytes;
  return count;
}
extern "C" size_t xp_test_live_bytes() {
  size_t total = 0;
  for (const auto& entry : liveSizes) total += entry.second;
  return total;
}
#endif

#ifdef XP_FFI_HOST_FAULT_INJECTION
#ifdef XP_PARA_LINK_FAULT_INJECTION
static size_t failArrayBytes = 0;
static size_t arrayFailures = 0;
extern "C" void xp_test_fail_array_bytes(size_t bytes) {
  failArrayBytes = bytes;
  arrayFailures = 0;
}
extern "C" size_t xp_test_array_failures() { return arrayFailures; }
void* operator new[](size_t size, const std::nothrow_t&) noexcept {
  if (failArrayBytes && size == failArrayBytes) {
    ++arrayFailures;
    return nullptr;
  }
  return ::operator new[](size);
}
#endif
static size_t liveAllocations = 0;
static size_t allocationAttempts = 0;
extern "C" size_t xp_test_allocation_attempts() { return allocationAttempts; }
extern "C" size_t xp_test_live_allocations() { return liveAllocations; }
static size_t allocationsLeft = SIZE_MAX;
extern "C" void xp_test_fail_allocation_after(size_t count) {
  allocationsLeft = count;
  allocationAttempts = 0;
}
static bool failAllocation() {
  ++allocationAttempts;
  if (allocationsLeft == SIZE_MAX) return false;
  if (allocationsLeft == 0) return true;
  --allocationsLeft;
  return false;
}
#elif defined(XP_FFI_HOST_CSS_FAULT_INJECTION)
static thread_local size_t failAfter = SIZE_MAX;
static thread_local size_t attempts = 0;
extern "C" void cssTestFailAllocation(size_t index) {
  failAfter = index;
  attempts = 0;
}
extern "C" size_t cssTestAllocationAttempts() { return attempts; }
static bool failAllocation() {
  const bool result = attempts == failAfter;
  ++attempts;
  return result;
}
#else
static bool failAllocation() { return false; }
#endif

#ifdef XP_FFI_HOST_BLOCK_HOOK
// Records that need more than word alignment report no size.
extern "C" bool xp_test_heap_block(size_t size);
static bool refuseBlock(size_t size) { return !xp_test_heap_block(size) || failAllocation(); }
#else
static bool refuseBlock(size_t) { return failAllocation(); }
#endif

#ifdef XP_LCP_ORACLE
#include <Memory.h>
#endif
static void* recordAllocation(void* ptr, size_t size) {
#ifdef XP_LCP_ORACLE
  if (size == protection_test::bookBytes) {
    if (protection_test::allocationFailure == 1) {
      std::free(ptr);
      return nullptr;
    }
    protection_test::liveBook = ptr;
  }
#endif
#ifdef XP_CHAPTER_SINK_FAULT_INJECTION
  if (ptr) liveSizes[ptr] = size;
#else
  (void)size;
#endif
#ifdef XP_FFI_HOST_FAULT_INJECTION
  if (ptr) ++liveAllocations;
#endif
  return ptr;
}

#ifdef XP_FFI_HOST_EXTERNAL_HEAP
// TocBoundaryTest owns the allocator, including the Rust normalization scratch.
extern "C" void* heap_caps_malloc(size_t, uint32_t);
extern "C" void* heap_caps_realloc(void*, size_t, uint32_t);
extern "C" void heap_caps_free(void*);
#else
extern "C" void* heap_caps_malloc(size_t size, uint32_t) {
  return refuseBlock(size) ? nullptr : recordAllocation(std::malloc(size), size);
}
extern "C" void* heap_caps_aligned_alloc(size_t alignment, size_t size, uint32_t) {
  if (refuseBlock(0)) return nullptr;
  void* result = nullptr;
  return posix_memalign(&result, alignment, size) == 0 ? recordAllocation(result, size) : nullptr;
}
extern "C" void* heap_caps_realloc(void* ptr, size_t size, uint32_t) {
  if (failAllocation()) return nullptr;
  const auto address = reinterpret_cast<uintptr_t>(ptr);
  void* result = std::realloc(ptr, size);
  if (!result) return nullptr;
#ifdef XP_CHAPTER_SINK_FAULT_INJECTION
  if (address) liveSizes.erase(reinterpret_cast<void*>(address));
  liveSizes[result] = size;
#endif
#ifdef XP_FFI_HOST_FAULT_INJECTION
  if (!address) ++liveAllocations;
#else
  (void)address;
#endif
  return result;
}
extern "C" void heap_caps_free(void* ptr) {
#ifdef XP_CHAPTER_SINK_FAULT_INJECTION
  if (ptr) liveSizes.erase(ptr);
#endif
#ifdef XP_FFI_HOST_FAULT_INJECTION
  if (ptr) --liveAllocations;
#endif
  std::free(ptr);
}

#endif

// Isolated ABI suites link the whole Rust archive without the C++ page sink.
extern "C" __attribute__((weak)) void xp_ble_log(bool, const char*, ...) { std::abort(); }

extern "C" __attribute__((weak)) bool xp_xtc_image_exists(void*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_xtc_image_open_source(void*, const char*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_xtc_read_prefix(const char*, uint8_t*, size_t) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_xtc_image_available(void*) { std::abort(); }
extern "C" __attribute__((weak)) int32_t xp_xtc_image_read(void*, uint8_t*, size_t) { std::abort(); }
extern "C" __attribute__((weak)) size_t xp_xtc_image_write(void*, const uint8_t*, size_t) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_xtc_image_open_output(void*) { std::abort(); }

// Chapter suites override this with the real destructor; accidental use fails.
extern "C" __attribute__((weak)) void xp_chapter_release_block(void*) { std::abort(); }

#ifndef XP_FFI_HOST_EXTERNAL_ASSETS
// The book allocation oracle supplies its own tracked asset allocator.
// Asset DEFAULT allocations use the host heap while preserving fault accounting.
extern "C" void* xp_assets_platform_alloc(size_t bytes, uint32_t caps) {
  return caps == 3 ? heap_caps_malloc(bytes, 0) : nullptr;
}
extern "C" void* xp_assets_platform_realloc(void* data, size_t bytes, uint32_t caps) {
  return caps == 3 ? heap_caps_realloc(data, bytes, 0) : nullptr;
}
extern "C" void xp_assets_platform_free(void* data) { heap_caps_free(data); }
#endif

// Some standalone tests link the app-test archive without including its fixture ABI.
// The weak abort stubs below only need an opaque pointer to that table.
#ifndef XP_APP_TEST
struct XpAppLegacy;
#endif

// Suites without keyboard physical services must fail if they enter that route.
#include <xp_ui_keyboard.h>
extern "C" {
__attribute__((weak)) void* xp_keyboard_launch() { std::abort(); }
__attribute__((weak)) void xp_keyboard_release_launch(void*) { std::abort(); }
__attribute__((weak)) XpUiKeyboardLayouts xp_keyboard_layouts() { std::abort(); }
__attribute__((weak)) void xp_keyboard_snapshot(void*, XpUiKeyboardViewLayout*, uint16_t*, uint8_t*) { std::abort(); }
__attribute__((weak)) void xp_keyboard_text_lock(void*, uint8_t) { std::abort(); }
static const uint8_t* noKeyboardMask() { std::abort(); }
__attribute__((weak)) extern const XpKeyboardAssets XP_KEYBOARD_ASSETS{0, 0, noKeyboardMask, noKeyboardMask,
                                                                       noKeyboardMask};
__attribute__((weak)) void* xp_test_keyboard_plan() { return nullptr; }
__attribute__((weak)) void xp_keyboard_chrome(void*, const XpUiCommand*, XpUiRect, XpAppText, const XpAppText*) {
  std::abort();
}
__attribute__((weak)) void xp_keyboard_deliver(const XpAppLegacy*, void*, XpAppText, uint8_t) { std::abort(); }
}

#include <xp_dialog.h>
extern "C" {
__attribute__((weak)) void xp_dialog_footer(XpUiRect, const XpAppText*) { std::abort(); }
__attribute__((weak)) void xp_dialog_log(const char*, uint8_t, uint32_t) { std::abort(); }
__attribute__((weak)) void xp_dialog_deliver(const XpAppLegacy*, void*, uint8_t, uint32_t) { std::abort(); }
}

// Suites without BMP files link the Rust reader but must never open one.
class HalFile;
extern "C" {
__attribute__((weak)) bool xp_native_bitmap_open(HalFile*, const char*, const char*) { std::abort(); }
__attribute__((weak)) void xp_native_bitmap_close(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_native_bitmap_is_open(const HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_native_bitmap_seek(HalFile*, uint64_t) { std::abort(); }
__attribute__((weak)) void xp_native_bitmap_skip(HalFile*, uint32_t) { std::abort(); }
__attribute__((weak)) int xp_native_bitmap_byte(HalFile*) { std::abort(); }
__attribute__((weak)) int xp_native_bitmap_read(HalFile*, uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) size_t xp_native_bitmap_write(HalFile*, const uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) uint64_t xp_native_bitmap_size(HalFile*) { std::abort(); }
__attribute__((weak)) const uint8_t* xp_native_bitmap_levels() { std::abort(); }
__attribute__((weak)) void xp_native_bitmap_log(uint8_t, uint32_t) { std::abort(); }
}

// Shipping archives use the SDK surface only on a live catalog visit.
extern "C" {
__attribute__((weak)) void* xp_native_details_surface(XpAppText, bool) { std::abort(); }
__attribute__((weak)) void xp_native_details_drop(void*, bool) { std::abort(); }
__attribute__((weak)) void* xp_native_details_pages(void*) { std::abort(); }
__attribute__((weak)) void xp_native_details_first(void*) { std::abort(); }
__attribute__((weak)) bool xp_native_details_buffered(void*, const XpUiScene*, const char* const*) { std::abort(); }
}

// Default-heap Definition blocks have a separate host observation/failure seam.
extern "C" __attribute__((weak)) void* xp_test_definition_malloc(size_t bytes) { return std::malloc(bytes); }
extern "C" __attribute__((weak)) void xp_test_definition_free(void* data) { std::free(data); }
extern "C" __attribute__((weak)) void xp_test_definition_copied(const uint8_t*, uint8_t*, size_t) {}

// The buffered header fixture supplies the real callbacks. Other archives must never paint.
#include <xp_app_header.h>
extern "C" __attribute__((weak))
const XpHeaderServices XP_HEADER_SERVICES = {[](void*, XpHeaderFacts*, XpUiRect*) { std::abort(); },
                                             [](XpHalBatteryServices*, bool*) -> XpHalBattery* { std::abort(); },
                                             []() -> bool { std::abort(); },
                                             [](XpHalClockServices*) -> XpHalClock* { std::abort(); },
                                             [](int64_t, uint8_t*, uint8_t*) { std::abort(); },
                                             [](XpUiRect) { std::abort(); }};

// Reader icon traces link the real assets. Other host archives must never draw.
#include <xp_ui_reader_chrome.h>
extern "C" __attribute__((weak)) const XpReaderIcons XP_READER_ICONS = {
    nullptr, nullptr, {}, {}, []() -> const uint8_t* { std::abort(); }, []() -> XpUiPlan* { std::abort(); }, nullptr};

#ifndef XP_APP_TEST
// Translation archives link the buffered panel, but must never drive hardware.
extern "C" __attribute__((weak)) const void* const XP_XTC_PHYSICAL[8] = {};
extern "C" __attribute__((weak)) const uint8_t* const XP_MODE_ICONS[5] = {};
extern "C" __attribute__((weak)) const char* const XP_BOOT_VERSION = "";
extern "C" __attribute__((weak)) const char* const XP_BOOT_PRODUCT = "";
struct FileArea {
  XpUiRect safe;
  int16_t hints, side;
  bool icons, extensions;
};
extern "C" __attribute__((weak)) FileArea xp_files_area() { std::abort(); }
struct ReaderView {
  int16_t width, height, hints;
  int16_t top, spacing, header, side, menu, row;
  uint8_t radius;
};
struct ReaderInsets {
  int16_t top, right, bottom, left;
};
struct XtcPanel {
  int16_t width, height, top, bottom, bar;
  uint8_t mode, title;
};
struct XtcFooter {
  uint8_t kind, theme, touch;
};
extern "C" __attribute__((weak)) ReaderView xp_reader_view() { std::abort(); }
extern "C" __attribute__((weak)) XpUiRect xp_reader_rect(bool) { std::abort(); }
extern "C" __attribute__((weak)) ReaderInsets xp_reader_insets() { std::abort(); }
extern "C" __attribute__((weak)) XtcPanel xp_xtc_panel() { std::abort(); }
extern "C" __attribute__((weak)) XtcFooter xp_xtc_footer() { std::abort(); }
extern "C" __attribute__((weak)) const char* xp_boot_panic() { std::abort(); }
extern "C" __attribute__((weak)) void logStartupActivity(bool, bool) { std::abort(); }
extern "C" __attribute__((weak)) void xp_boot_forget(void*) { std::abort(); }
extern "C" __attribute__((weak)) void xp_boot_failed() { std::abort(); }
extern "C" __attribute__((weak)) bool xp_panel_toggle() { std::abort(); }
extern "C" __attribute__((weak)) uint8_t xp_panel_brightness() { std::abort(); }
extern "C" __attribute__((weak)) uint8_t xp_panel_warmth() { std::abort(); }
extern "C" __attribute__((weak)) bool xp_panel_has_warmth() { std::abort(); }
extern "C" __attribute__((weak)) bool xp_panel_has_touch() { std::abort(); }
extern "C" __attribute__((weak)) uint8_t xp_panel_orientation() { std::abort(); }
extern "C" __attribute__((weak)) void xp_panel_set_warmth(uint8_t) { std::abort(); }
extern "C" __attribute__((weak)) void xp_panel_promote() { std::abort(); }
extern "C" __attribute__((weak)) void xp_panel_log(bool) { std::abort(); }
extern "C" __attribute__((weak)) const uint8_t* const XP_PANEL_ICONS[8] = {};

// Production archives used by the translation oracle have no live option widget.
struct HostOptionAccess {
  int32_t (*begin)(const void*, int16_t, XpAppText*, XpUiRect*);
  int32_t (*window)(const void*, XpUiRect, int32_t, int32_t*);
  XpAppText (*row)(const void*, XpUiRect, int32_t, bool, uint8_t*);
  void (*publish)(const void*);
};
extern "C" __attribute__((weak)) const HostOptionAccess XP_EPUB_OPTIONS = {
    [](const void*, int16_t, XpAppText*, XpUiRect*) -> int32_t { std::abort(); },
    [](const void*, XpUiRect, int32_t, int32_t*) -> int32_t { std::abort(); },
    [](const void*, XpUiRect, int32_t, bool, uint8_t*) -> XpAppText { std::abort(); },
    [](const void*) { std::abort(); }};
#endif

// App tests that open File Transfer override this physical table. Other host
// compositions fail immediately if they accidentally route a mode activity here.
#include <xp_files_physical.h>
#include <xp_library_list.h>
#include <xp_library_physical.h>
extern "C" __attribute__((weak)) const XpLibraryPhysical XP_LIBRARY_PHYSICAL = {};
#include <xp_network_owner.h>
#include <xp_section.h>
__attribute__((weak)) void xp_settings_languages(XpLanguages*) { std::abort(); }
__attribute__((weak)) void xp_settings_apply_language(uint8_t) { std::abort(); }
__attribute__((weak)) XpAboutHardware xp_settings_hardware() { std::abort(); }
__attribute__((weak)) bool xp_settings_sd_usage(uint64_t*, uint64_t*) { std::abort(); }
#include <xp_viewer_physical.h>
__attribute__((weak)) void xp_settings_set_timezone(const char*) { std::abort(); }
__attribute__((weak)) XpSectionFacts xp_settings_facts() { std::abort(); }
__attribute__((weak)) const char* xp_settings_active_font() { std::abort(); }
__attribute__((weak)) void xp_settings_font_bound(const char*, bool, bool) { std::abort(); }
__attribute__((weak)) bool xp_settings_wifi_active() { std::abort(); }
__attribute__((weak)) void xp_settings_disconnect() { std::abort(); }
__attribute__((weak)) bool xp_settings_prepare_restart() { std::abort(); }
__attribute__((weak)) void xp_settings_restart() { std::abort(); }
__attribute__((weak)) bool xp_settings_calibrate() { std::abort(); }
__attribute__((weak)) const char* xp_settings_option(void*, unsigned) { std::abort(); }
__attribute__((weak)) void xp_settings_clear() { std::abort(); }
__attribute__((weak)) size_t xp_settings_finish_scan(void*) { std::abort(); }
__attribute__((weak)) bool xp_settings_plugin(void*, size_t, bool*, bool*, bool*) { std::abort(); }
__attribute__((weak)) void xp_settings_keep(void*, size_t, size_t) { std::abort(); }
__attribute__((weak)) XpPluginSubscriber* xp_settings_subscriptions(void*, size_t, XpPluginSubscriptionOps*) {
  std::abort();
}
__attribute__((weak)) void xp_settings_release_plugins(void*) { std::abort(); }
// Non-App host archives link the firmware factory without opening a directory.
__attribute__((weak)) void xp_browser_popup_init(OptionPopup*) { std::abort(); }
__attribute__((weak)) void xp_browser_popup_destroy(OptionPopup*) { std::abort(); }
__attribute__((weak)) void xp_browser_popup_show(OptionPopup*, const char*, const char* const*, int, int*) {
  std::abort();
}
__attribute__((weak)) XpFilesGesture xp_browser_gesture() { std::abort(); }
#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
__attribute__((weak)) const uint8_t* xp_browser_mask(uint8_t, uint16_t) { std::abort(); }
#endif
extern "C" __attribute__((weak)) const XpViewerPhysical XP_VIEWER_PHYSICAL = {};
extern "C" __attribute__((weak)) const XpLibraryStorage XP_LIBRARY_STORAGE = {};
#include <xp_settings_table.h>
#include <xp_source_cover.h>

#include "../support/xp_recent_store.h"
extern "C" __attribute__((weak)) const XpSourceCover XP_SOURCE_COVER = {};
extern "C" __attribute__((weak)) const XpRecentStorage XP_RECENT_STORAGE = {};
#include "../support/xp_wifi_store.h"
extern "C" __attribute__((weak)) const XpSettingsStorage XP_SETTINGS_STORAGE = {};
// The first field is one byte past a word boundary in CrossPointSettings.
alignas(4) static uint8_t settingsRecord[1 + 704];
extern "C" __attribute__((weak)) uint8_t* xp_settings_record() { return settingsRecord + 1; }
extern "C" __attribute__((weak)) XpSettingsProbes xp_settings_board() { return {}; }
extern "C" __attribute__((weak)) void xp_settings_plugins_begin(void*, const char* const*, XpPluginLocationOps*) {
  std::abort();
}
extern "C" __attribute__((weak)) void xp_settings_plugins_end(void*) { std::abort(); }
extern "C" __attribute__((weak)) void* xp_settings_folders_new(XpDictionaryRegistry*) { std::abort(); }
extern "C" __attribute__((weak)) size_t xp_settings_folders_count(const void*) { std::abort(); }
extern "C" __attribute__((weak)) void xp_settings_folders_swap(void*, size_t, size_t) { std::abort(); }
extern "C" __attribute__((weak)) const char* xp_settings_folder(const void*, size_t) { std::abort(); }
extern "C" __attribute__((weak)) void xp_settings_folders_delete(void*) { std::abort(); }
extern "C" __attribute__((weak)) const char* xp_test_label(uint16_t) { std::abort(); }
extern "C" __attribute__((weak)) const XpWifiStorage XP_WIFI_STORAGE = {};
extern "C" __attribute__((weak)) const XpNetworkModesPhysical XP_NETWORK_MODES_PHYSICAL = {
    [](void*, XpUiSettingsLayout*) { std::abort(); }, [](void*) -> XpNetworkModeRows { std::abort(); },
    [](int32_t, uint16_t) { std::abort(); }, [](uint8_t) { std::abort(); }};

// AppScreenOwners supplies the frozen fixture table. Rust unit tests call their
// own fixtures directly and firmware uses the real settings sampler and masks.
extern "C" XpNetworkModeRows xp_mode_fixture_rows(void* object) { return XP_NETWORK_MODES_PHYSICAL.rows(object); }
extern "C" XpUiSettingsLayout xp_mode_fixture_layout(void* object) {
  XpUiSettingsLayout layout{};
  XP_NETWORK_MODES_PHYSICAL.layout(object, &layout);
  return layout;
}
extern "C" void xp_mode_scroll(int32_t delta, uint16_t count) {
  XP_NETWORK_MODES_PHYSICAL.scroll_diagnostic(delta, count);
}
extern "C" void xp_mode_scene_error(bool invalid) { XP_NETWORK_MODES_PHYSICAL.scene_diagnostic(invalid); }

// Wi-Fi App fixtures provide their own table; unrelated suites must not enter it.
extern "C" __attribute__((weak)) void* xp_wifi_mutex_create() { std::abort(); }
extern "C" __attribute__((weak)) void xp_wifi_mutex_destroy(void*) { std::abort(); }
extern "C" __attribute__((weak)) const XpWifiPhysical XP_WIFI_PHYSICAL = {
    [](void*, uint8_t) { std::abort(); },
    [](void*, XpUiWifiLayout*) { std::abort(); },
    [](uint8_t*) -> int32_t { std::abort(); },
    [] { std::abort(); },
    [] { std::abort(); },
    [] { std::abort(); },
    []() -> int32_t { std::abort(); },
    [](uint32_t, char*) { std::abort(); },
    [](uint32_t) -> int32_t { std::abort(); },
    [](uint32_t) -> uint8_t { std::abort(); },
    [] { std::abort(); },
    [](const char*, const char*, uint8_t) { std::abort(); },
    []() -> int32_t { std::abort(); },
    [](char*) { std::abort(); },
#ifndef ARDUINO
    [] { std::abort(); },
#endif
    []() -> uint8_t { std::abort(); },
    []() -> uint8_t { std::abort(); },
    [] { std::abort(); },
#ifndef ARDUINO
    [](XpWifiDiagnostic, XpAppText, uint32_t) { std::abort(); },
#endif
};

#include <xp_settings_shell.h>
extern "C" {
__attribute__((weak)) void xp_settings_shell_metrics(XpUiUtilityFacts*, XpUiSettingsLayout*) { std::abort(); }
__attribute__((weak)) void xp_settings_shell_theme_reload(bool) { std::abort(); }
}

// Isolated core/ABI suites do not instantiate the physical renderer. Real
// renderer fixtures override these leaves; unexpected routing must fail.
#include <xp_font_registry.h>
#include <xp_plugin.h>
extern "C" __attribute__((weak)) uint32_t xp_event_now() { return 0; }
extern "C" __attribute__((weak)) const XpPluginSubscriber* xp_event_table() {
  static const XpPluginSubscriber empty[XP_PLUGIN_MAX_EVENT_PLUGINS]{};
  return empty;
}
extern "C" __attribute__((weak)) XpPluginSpan xp_event_file(void*, const char*, size_t) { abort(); }
extern "C" __attribute__((weak)) bool xp_event_write(const char*, XpPluginSpan) { abort(); }
extern "C" __attribute__((weak)) bool xp_event_exists(const char*) { abort(); }
extern "C" __attribute__((weak)) void xp_event_remove(const char*) { abort(); }
extern "C" __attribute__((weak)) bool xp_event_rename(const char*, const char*) { abort(); }
extern "C" __attribute__((weak)) void xp_event_denied(const char*, bool) { abort(); }
extern "C" __attribute__((weak)) void xp_event_restore_error(const char*) { abort(); }
extern "C" __attribute__((weak)) void xp_event_finished(const XpPluginSubscriber*, bool, bool) { abort(); }
extern "C" __attribute__((weak)) void xp_event_request(void*, size_t) { abort(); }
extern "C" __attribute__((weak)) void xp_event_header(void*, XpPluginSpan, XpPluginSpan) { abort(); }
extern "C" __attribute__((weak)) bool xp_event_prepare(void*, XpPluginSpan, const char*, XpPluginSpan, const char*,
                                                       uint32_t, uint32_t, XpPluginTransport*) {
  abort();
}
extern "C" __attribute__((weak)) void xp_plugin_catalog_prepare(void*, void*, XpPluginSpan, XpPluginSpan, XpPluginSpan,
                                                                size_t, const char*, XpPluginTransport*) {
  abort();
}
extern "C" __attribute__((weak)) void xp_event_release(void*) { abort(); }
#include <xp_sd_physical.h>
extern "C" {
__attribute__((weak)) const XpLoadedFonts* xp_native_chapter_font_owner(void*) { std::abort(); }
__attribute__((weak)) bool xp_native_plugin_metadata(XpPluginMetadataStorage*, const char*, XpPluginBuffer*) {
  std::abort();
}
__attribute__((weak)) size_t heap_caps_get_largest_free_block(uint32_t) { return 200 * 1024; }
__attribute__((weak)) void xp_native_sd_handle_init(XpSdFileSlot*) { std::abort(); }
__attribute__((weak)) void xp_native_sd_handle_destroy(XpSdFileSlot*) { std::abort(); }
__attribute__((weak)) bool xp_native_sd_source_identity(const char*, uint32_t*) { std::abort(); }
__attribute__((weak)) uint8_t xp_native_sd_file_open(XpSdFileSlot*, const char*, uint32_t*) { std::abort(); }
__attribute__((weak)) int32_t xp_native_sd_file_read(XpSdFileSlot*, uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) uint8_t xp_native_sd_file_seek(XpSdFileSlot*, uint32_t) { std::abort(); }
__attribute__((weak)) void xp_native_sd_file_close(XpSdFileSlot*) { std::abort(); }
__attribute__((weak)) uint8_t* xp_native_sd_allocate(size_t bytes,
#ifdef XP_SD_FONT_CATALOG
                                                     uint8_t
#else
                                                     bool
#endif
) {
  return static_cast<uint8_t*>(std::malloc(bytes));
}
__attribute__((weak)) void xp_native_sd_free(uint8_t* bytes, bool) { std::free(bytes); }
__attribute__((weak)) void xp_native_sd_diagnostic(const char*, uint32_t, const uint32_t*, uint32_t, uint32_t, bool
#ifdef XP_SD_FONT_CATALOG
                                                   ,
                                                   const char*
#endif
) {
  std::abort();
}
#ifdef XP_SD_FONT_CATALOG
extern "C" __attribute__((weak)) int32_t xp_native_sd_directory_open(XpSdFileSlot*, const char*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_native_sd_directory_next(XpSdFileSlot*, char*, bool*, bool) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_native_sd_path_exists(const char*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_native_sd_inspect(const char*, uint16_t*, bool*) { std::abort(); }
#endif
__attribute__((weak)) size_t heap_caps_get_free_size(uint32_t) { return 200 * 1024; }
__attribute__((weak)) int64_t esp_timer_get_time() { return 0; }
__attribute__((weak)) void* fiFontMalloc(size_t n) { return std::malloc(n); }
__attribute__((weak)) void fiFontFree(void* p) { std::free(p); }
__attribute__((weak)) void xp_native_font_cache_diagnostic(const void*, uint32_t, uint32_t, uint32_t, uint32_t,
                                                           uint32_t) {
  std::abort();
}
__attribute__((weak)) uint8_t xp_native_font_compat_resolve(void*, int32_t, uint8_t) { std::abort(); }
__attribute__((weak)) int32_t xp_native_font_compat_prewarm(void*, int32_t, uint8_t, const char*, uint8_t, uint8_t,
                                                            uint8_t, uint8_t) {
  std::abort();
}
__attribute__((weak)) void xp_native_font_compat_clear(void*, int32_t, uint8_t, uint8_t) { std::abort(); }
__attribute__((weak)) void xp_native_font_compat_reset(void*, int32_t) { std::abort(); }
__attribute__((weak)) const uint8_t* xp_native_sd_font_bitmap(const void*, const void*) { std::abort(); }
__attribute__((weak)) void xp_native_sd_font_view(void*, int32_t, XpNativeFamily*, XpGlyphSource*) { std::abort(); }
__attribute__((weak)) void xp_native_sd_font_resident_slice(void*, int32_t, uint8_t, const uint8_t*, size_t, uint8_t) {
  std::abort();
}
__attribute__((weak)) uint8_t xp_native_sd_font_load(void*, int32_t) { std::abort(); }
__attribute__((weak)) void xp_native_font_diagnostic(void*, uint32_t, uint32_t) { std::abort(); }
__attribute__((weak)) void* xp_native_bidi_acquire(size_t, size_t) { std::abort(); }
__attribute__((weak)) void xp_native_bidi_release() { std::abort(); }
}

#include <xp_button_hints.h>
extern "C" __attribute__((weak))
const XpButtonHints XP_BUTTON_HINTS = {[](const void*, XpButtonHintFacts*) { std::abort(); }};
#include <xp_page_paint.h>
extern "C" {
__attribute__((weak)) void xp_native_page_test_glyph(const void*, const XpGlyphPlacement*, int32_t, int32_t, uint8_t) {}
__attribute__((weak)) bool xp_test_thumbnail_rows(void*, int32_t, int32_t, void*,
                                                  void (*)(void*, int32_t, const uint8_t*)) {
  std::abort();
}
__attribute__((weak)) uint8_t xp_native_render_target(XpPageTarget*) { std::abort(); }
__attribute__((weak)) size_t xp_native_page_image_file(XpPageImageFile*, XpPageImageFileOp, const uint8_t*, uint8_t*,
                                                       size_t) {
  std::abort();
}
__attribute__((weak)) uint32_t xp_native_page_jpeg(XpPageJpeg*, XpPageJpegOp, uint32_t) { std::abort(); }
__attribute__((weak)) void xp_native_page_jpeg_log(const XpPageJpeg*, uint32_t, uint32_t) { std::abort(); }
__attribute__((weak)) uint8_t xp_native_page_image_write(void*, const uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) void xp_native_page_image_codec_log(const XpPageImageCodecLog*, uint32_t, uint32_t, uint32_t,
                                                          uint32_t, uint32_t) {
  std::abort();
}
__attribute__((weak)) void xp_native_page_image_log(void*, const XpPageImage*, const uint8_t*, uint32_t, int32_t,
                                                    int32_t) {
  std::abort();
}
}

// Archives without app-test also contain native definition storage and reader sync imports.
#include <xp_catalog_physical.h>
#include <xp_epub_session.h>
#include <xp_sleep_sync.h>
#include <xp_sync_exchange.h>
#include <xp_theme_tokens.h>
extern "C" {
__attribute__((weak)) XpNetworkScreen xp_native_network_screen(XpUiListStyle*, XpUiRect*, bool) { std::abort(); }
__attribute__((weak)) int32_t xp_dict_file_read(void*, uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) size_t xp_dict_file_write(void*, const uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) bool xp_dict_file_seek(void*, size_t) { std::abort(); }
__attribute__((weak)) size_t xp_dict_file_position(void*) { std::abort(); }
__attribute__((weak)) size_t xp_dict_file_size(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_syn_error(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_open_init(void*, XpDictionaryView, XpDictionaryOpenStorage*, XpDictionaryOpen*) {
  std::abort();
}
__attribute__((weak)) bool xp_dict_open_exists(void*, uint8_t) { std::abort(); }
__attribute__((weak)) bool xp_dict_open_ifo(void*, XpDictionaryFile*) { std::abort(); }
__attribute__((weak)) void xp_dict_open_close_ifo(void*) { std::abort(); }
__attribute__((weak)) size_t xp_dict_open_length(void*) { std::abort(); }
__attribute__((weak)) bool xp_dict_open_allocate(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_open_finish(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_open_diagnostic(void*, uint8_t, size_t) { std::abort(); }
__attribute__((weak)) void xp_dict_open_drop(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_index_init(void*, bool, XpDictionaryIndexStorage*, XpDictionaryIndex*) {
  std::abort();
}
__attribute__((weak)) bool xp_dict_index_open_source(void*) { std::abort(); }
__attribute__((weak)) bool xp_dict_index_open_sidecar(void*) { std::abort(); }
__attribute__((weak)) uint8_t xp_dict_index_start(void*, uint8_t**, size_t*) { std::abort(); }
__attribute__((weak)) void xp_dict_index_finish(void*, uint8_t, const XpDictionaryScan*) { std::abort(); }
__attribute__((weak)) void xp_dict_index_drop(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_data_init(void*, void*, XpDictionaryLocation, bool, XpDictionaryDataStorage*,
                                             XpDictionaryDefinition*) {
  std::abort();
}
__attribute__((weak)) size_t xp_dict_heap() { std::abort(); }
__attribute__((weak)) bool xp_dict_data_open(void*, uint8_t) { std::abort(); }
__attribute__((weak)) bool xp_dict_data_open_zip(void*, XpDictionaryZip*) { std::abort(); }
__attribute__((weak)) void xp_dict_data_close_tmp(void*) { std::abort(); }
__attribute__((weak)) uint8_t* xp_dict_data_resize(void*, size_t, bool) { std::abort(); }
__attribute__((weak)) uint8_t* xp_dict_data_decoded(void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_dict_data_commit_decoded(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_data_diagnostic(void*, uint8_t, uint32_t, uint32_t, uint32_t) { std::abort(); }
__attribute__((weak)) size_t xp_dict_data_output_length(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_data_drop(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_search_init(const XpDictionaryQuery*, XpDictionarySearchStorage*,
                                               XpDictionaryLookup*) {
  std::abort();
}
__attribute__((weak)) bool xp_dict_search_open_file(void*, uint8_t) { std::abort(); }
__attribute__((weak)) void xp_dict_search_close_file(void*, uint8_t) { std::abort(); }
__attribute__((weak)) void xp_dict_search_syn_error(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_search_seek_error(void*, bool, uint32_t) { std::abort(); }
__attribute__((weak)) bool xp_dict_entry_allocate(void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_dict_entry_finish(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_search_prepare_append(void*, const uint8_t*, XpDictionaryLocation,
                                                         XpDictionaryAppend*) {
  std::abort();
}
__attribute__((weak)) void xp_dict_search_append_error(void*, uint8_t, size_t) { std::abort(); }
__attribute__((weak)) XpDictionaryView xp_dict_search_headword(void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_dict_search_close(void*) { std::abort(); }
__attribute__((weak)) void xp_dict_search_title(void*, XpDictionaryView) { std::abort(); }
__attribute__((weak)) XpDictionaryLocation xp_dict_location(void*, size_t) { std::abort(); }
__attribute__((weak)) uint8_t* xp_dict_search_resize(void*, size_t, size_t, size_t*) { std::abort(); }
__attribute__((weak)) void xp_dict_search_diagnostic(void*, uint8_t, uint32_t, uint32_t) { std::abort(); }
__attribute__((weak)) void xp_dict_search_drop(void*) { std::abort(); }
__attribute__((weak)) XpDictionaryView xp_reader_folder(XpEpubLookupStorage*, void**) { std::abort(); }
__attribute__((weak)) XpDictionaryState xp_reader_index(XpEpubLookupStorage*) { std::abort(); }
__attribute__((weak)) void xp_reader_yield(void*) { std::abort(); }
__attribute__((weak)) XpDictionaryQuery xp_reader_query(XpEpubLookupStorage*) { std::abort(); }
__attribute__((weak)) XpDictionaryQuery xp_reader_payload(XpDefinitionPayloadStorage*, uint8_t, XpEpubLookupStorage*,
                                                          XpAppText) {
  std::abort();
}
__attribute__((weak)) XpSyncAccount xp_extension_account(void) { std::abort(); }
__attribute__((weak)) void* xp_extension_open(void) { std::abort(); }
__attribute__((weak)) void xp_extension_close(void*) { std::abort(); }
__attribute__((weak)) void xp_extension_heap(size_t*, size_t*) { std::abort(); }
__attribute__((weak)) bool xp_extension_begin(void*, XpSyncSpan) { std::abort(); }
__attribute__((weak)) XpSyncSpan xp_extension_custom(size_t, bool) { std::abort(); }
__attribute__((weak)) void xp_extension_header(void*, XpSyncSpan, XpSyncSpan) { std::abort(); }
__attribute__((weak)) void xp_extension_credential(void*, XpSyncSpan, bool) { std::abort(); }
__attribute__((weak)) XpSyncReply xp_extension_send(void*, const char*, uint8_t*, size_t, size_t) { std::abort(); }
__attribute__((weak)) bool xp_exchange_exists(const char*) { std::abort(); }
__attribute__((weak)) XpSyncSpan xp_exchange_read(void*, const char*, const char*, size_t) { std::abort(); }
__attribute__((weak)) void xp_exchange_text_init(void*, XpSyncSpan, bool, size_t, bool) { std::abort(); }
__attribute__((weak)) XpSyncSpan xp_exchange_text_view(const void*) { std::abort(); }
__attribute__((weak)) void xp_exchange_text_drop(void*) { std::abort(); }
__attribute__((weak)) void xp_exchange_release(void*) { std::abort(); }
__attribute__((weak)) void xp_exchange_sidecar(void*, const char*, const char*, size_t) { std::abort(); }
__attribute__((weak)) void xp_exchange_mkdir(const char*) { std::abort(); }
__attribute__((weak)) bool xp_exchange_save(const char*, XpSyncSpan) { std::abort(); }
__attribute__((weak)) bool xp_exchange_open(void*, const char*) { std::abort(); }
__attribute__((weak)) size_t xp_exchange_size(void*) { std::abort(); }
__attribute__((weak)) int xp_exchange_read_at(void*, size_t, uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) void xp_exchange_close(void*) { std::abort(); }
__attribute__((weak)) void xp_exchange_mac(uint8_t*) { std::abort(); }
__attribute__((weak)) const XpHalTimeServices* xp_exchange_time(void) { std::abort(); }
__attribute__((weak)) XpHalClock* xp_exchange_clock(XpHalClockServices*) { std::abort(); }
__attribute__((weak)) uint32_t xp_exchange_age(void) { std::abort(); }
__attribute__((weak)) void xp_exchange_log(uint8_t, int) { std::abort(); }
}
extern "C" {
__attribute__((weak)) bool xp_sleep_sync_lend() { std::abort(); }
__attribute__((weak)) void xp_sleep_sync_stage(bool) { std::abort(); }
__attribute__((weak)) void* xp_sleep_sync_local() { std::abort(); }
__attribute__((weak)) void xp_sleep_sync_missing_metadata() { std::abort(); }
__attribute__((weak)) void xp_sleep_sync_failed() { std::abort(); }
__attribute__((weak)) const XpClippingTransport* xp_test_clipping_open(void*, XpAppText) { std::abort(); }
__attribute__((weak)) void xp_test_clipping_close(void*) { std::abort(); }
}
extern "C" __attribute__((weak)) const XpDefinitionStorage XP_DEFINITION_STORAGE = {};
extern "C" __attribute__((weak)) const XpHtmlStorage XP_HTML_STORAGE = {};
extern "C" __attribute__((weak)) const XpCatalogPhysical XP_CATALOG_PHYSICAL = {};
extern "C" __attribute__((weak)) XpThemeTokens xp_native_theme_tokens(int16_t) { std::abort(); }
extern "C" __attribute__((weak)) void xp_native_catalog_window(XpUiRect) { std::abort(); }
// The plugin catalog and Hub owners are linked from App::create; hosts never open them.
#include <xp_plugin_physical.h>
extern "C" __attribute__((weak)) const XpPluginPhysical XP_PLUGIN_PHYSICAL = {};
extern "C" {
__attribute__((weak)) void xp_ko_status(int) { std::abort(); }
__attribute__((weak)) void xp_ko_url(void*, XpSyncSpan) { std::abort(); }
__attribute__((weak)) void xp_ko_body(void*, XpSyncSpan) { std::abort(); }
__attribute__((weak)) void xp_ko_log(void*, uint32_t, int32_t, const XpKoOutput*) { std::abort(); }
__attribute__((weak)) void xp_ko_open(void*) { std::abort(); }
__attribute__((weak)) void xp_ko_close(void*) { std::abort(); }
__attribute__((weak)) XpKoAccount xp_ko_account() { std::abort(); }
__attribute__((weak)) XpSyncSpan xp_ko_secret(void*, bool) { std::abort(); }
__attribute__((weak)) XpKoHeader xp_ko_custom(size_t) { std::abort(); }
__attribute__((weak)) XpSyncSpan xp_ko_document(void*) { std::abort(); }
__attribute__((weak)) void xp_ko_input(const void*, XpKoInput*) { std::abort(); }
__attribute__((weak)) void xp_ko_receive(void*, const XpKoOutput*) { std::abort(); }
__attribute__((weak)) XpKoHeap xp_ko_heap(void*) { std::abort(); }
__attribute__((weak)) bool xp_ko_begin(void*) { std::abort(); }
__attribute__((weak)) void xp_ko_header(void*, XpSyncSpan, XpSyncSpan) { std::abort(); }
__attribute__((weak)) int xp_ko_get(void*) { std::abort(); }
__attribute__((weak)) int xp_ko_send(void*, const char*) { std::abort(); }
__attribute__((weak)) XpSyncSpan xp_ko_response(void*) { std::abort(); }
__attribute__((weak)) void xp_ko_end(void*) { std::abort(); }
__attribute__((weak)) bool xp_bookmark_digest(XpAppText, uint8_t*) { std::abort(); }
__attribute__((weak)) bool xp_test_web_move(const uint8_t*, size_t, const uint8_t*, size_t) { std::abort(); }
// Historical hosts never open the firmware's manual-sync transports.
struct HostKoStorage {
  XpSyncValue (*read)(void*, uint32_t);
  void (*write)(uint32_t, uint8_t, XpSyncSpan);
  void (*begin)(void*, XpStoreSink*, XpStorePersistOps*);
  void (*end)(void*, bool);
};
extern __attribute__((weak)) const HostKoStorage XP_KO_STORAGE = {};
__attribute__((weak)) XpSyncValue xp_ko_store_read(void* p, uint32_t field) { return XP_KO_STORAGE.read(p, field); }
__attribute__((weak)) void xp_ko_store_assign(uint32_t f, uint8_t n, XpSyncSpan s) { XP_KO_STORAGE.write(f, n, s); }

extern __attribute__((weak)) const uintptr_t XP_READER_SYNC[32] = {};
// Hosts never open the OPDS book browser or the catalog shell it runs in.
extern __attribute__((weak)) const uintptr_t XP_OPDS_BROWSER[8] = {};
__attribute__((weak)) bool xp_opds_open(void*, const char*) { std::abort(); }
__attribute__((weak)) bool xp_opds_ensure(const char*) { std::abort(); }
__attribute__((weak)) bool xp_opds_clear_directory(const char*) { std::abort(); }
__attribute__((weak)) const char* xp_opds_version() { std::abort(); }
__attribute__((weak)) bool xp_opds_cover_taken() { std::abort(); }
__attribute__((weak)) void xp_opds_truncated() { std::abort(); }
__attribute__((weak)) void xp_opds_mkdir_failed(const char*) { std::abort(); }
__attribute__((weak)) void xp_opds_not_epub(uint32_t) { std::abort(); }
__attribute__((weak)) void xp_opds_downloading(const char*, const char*) { std::abort(); }
__attribute__((weak)) void xp_opds_move_failed(const char*) { std::abort(); }
__attribute__((weak)) void xp_opds_details_memory() { std::abort(); }
__attribute__((weak)) void xp_opds_cover_heap() { std::abort(); }
__attribute__((weak)) void xp_opds_cover_failed(int32_t) { std::abort(); }
__attribute__((weak)) void xp_opds_tokens_failed(const char*) { std::abort(); }
__attribute__((weak)) void xp_opds_cache_failed(const char*) { std::abort(); }
__attribute__((weak)) void xp_opds_cache_checked(const char*) { std::abort(); }
extern __attribute__((weak)) const uintptr_t XP_OPDS_HTTP[6] = {};
__attribute__((weak)) uint32_t xp_reader_sync_request(void*, uint8_t, bool) { std::abort(); }
__attribute__((weak)) int32_t xp_history_zone(int64_t) { std::abort(); }
__attribute__((weak)) bool xp_history_write(uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) void xp_doc_init(void*) { std::abort(); }
__attribute__((weak)) void xp_doc_drop(void*) { std::abort(); }
__attribute__((weak)) bool xp_doc_open(void*, const uint8_t*) { std::abort(); }
__attribute__((weak)) uint32_t xp_doc_size(void*) { std::abort(); }
__attribute__((weak)) bool xp_doc_seek(void*, uint32_t) { std::abort(); }
__attribute__((weak)) int32_t xp_doc_read(void*, uint8_t*, uint32_t) { std::abort(); }
__attribute__((weak)) void xp_doc_begin(void*) { std::abort(); }
__attribute__((weak)) void xp_doc_add(void*, const uint8_t*, uint32_t) { std::abort(); }
__attribute__((weak)) void xp_doc_finish(void*, uint8_t*) { std::abort(); }
__attribute__((weak)) int32_t xp_reader_popup_index(const void*) { std::abort(); }
__attribute__((weak)) bool xp_reader_shared_back() { std::abort(); }
__attribute__((weak)) bool xp_reader_format_clock(uint8_t*, bool) { std::abort(); }
__attribute__((weak)) uint16_t xp_reader_battery() { std::abort(); }
__attribute__((weak)) bool xp_reader_charging() { std::abort(); }
__attribute__((weak)) int32_t xp_reader_status_offset() { std::abort(); }
}

// Existing list fixtures provide an in-memory recent store. Storage tests link
// the strong String and HAL operations from the shared store instead.
extern "C" {
// The isolated library fixture lends its own document operations while its
// recent-store guard is held. Other fixtures lend the Wi-Fi operations.
static thread_local bool recentDocument;
__attribute__((weak)) void xp_recent_mutex(bool take) {
  XP_RECENT_STORAGE.lock(take);
  recentDocument = take;
}
__attribute__((weak)) void xp_recent_remove_failed(XpStoreBytes) {}
__attribute__((weak)) void xp_recent_loaded(size_t) {}
__attribute__((weak)) void xp_recent_oom(size_t) {}
}

// Only the card oracles provide a HAL for builder operations.
extern "C" {
__attribute__((weak)) void xp_test_list_snapshot(bool) { std::abort(); }
__attribute__((weak)) bool xp_test_list_close(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_card_open(HalFile*, const char*) { std::abort(); }
__attribute__((weak)) bool xp_card_read_open(HalFile*, const char*) { std::abort(); }
__attribute__((weak)) bool xp_card_write_open(HalFile*, const char*) { std::abort(); }
__attribute__((weak)) bool xp_card_next(HalFile*, HalFile*) { std::abort(); }
__attribute__((weak)) void xp_card_drop(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_card_close(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_card_directory(HalFile*) { std::abort(); }
__attribute__((weak)) void xp_card_rewind(HalFile*) { std::abort(); }
__attribute__((weak)) size_t xp_card_name(HalFile*, char*, size_t) { std::abort(); }
__attribute__((weak)) uint32_t xp_card_time(HalFile*) { std::abort(); }
__attribute__((weak)) uint64_t xp_card_size(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_card_read_error(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_card_rmdir(const char*) { std::abort(); }
__attribute__((weak)) size_t xp_card_position(HalFile*) { std::abort(); }
__attribute__((weak)) bool xp_card_seek(HalFile*, size_t) { std::abort(); }
__attribute__((weak)) int xp_card_read(HalFile*, uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) size_t xp_card_write(HalFile*, const uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) bool xp_card_exists(const char*) { std::abort(); }
__attribute__((weak)) bool xp_card_remove(const char*) { std::abort(); }
__attribute__((weak)) bool xp_card_mkdir(const char*) { std::abort(); }
__attribute__((weak)) bool xp_card_rename(const char*, const char*) { std::abort(); }
__attribute__((weak)) uint32_t xp_card_now() { std::abort(); }
__attribute__((weak)) void xp_card_yield() { std::abort(); }
__attribute__((weak)) uint8_t* xp_card_zeroed(size_t) { std::abort(); }
__attribute__((weak)) void xp_card_free(uint8_t*) { std::abort(); }
__attribute__((weak)) void xp_card_error(const char*) { std::abort(); }
__attribute__((weak)) void xp_card_number(const char*, unsigned, const char*) { std::abort(); }
__attribute__((weak)) void xp_card_rejected(uint8_t) { std::abort(); }
__attribute__((weak)) void xp_card_info(const char*, const char*) { std::abort(); }
__attribute__((weak)) void xp_card_debug(const char*, unsigned) { std::abort(); }
__attribute__((weak)) void xp_card_sort(const char*, unsigned) { std::abort(); }
__attribute__((weak)) void xp_card_missing(const char*) { std::abort(); }
__attribute__((weak)) void xp_card_stage_failed(const char*) { std::abort(); }
__attribute__((weak)) void xp_card_short(unsigned, unsigned) { std::abort(); }
__attribute__((weak)) void xp_card_unsorted(unsigned) { std::abort(); }
__attribute__((weak)) void xp_card_incomplete(bool, bool, unsigned, unsigned) { std::abort(); }
__attribute__((weak)) void xp_card_unchanged(unsigned, unsigned, unsigned) { std::abort(); }
__attribute__((weak)) void xp_card_summary(const XpLibraryStats&) { std::abort(); }
__attribute__((weak)) bool xp_test_card_metadata(const uint8_t*, const uint8_t**, size_t*, const uint8_t**, size_t*) {
  std::abort();
}
}

extern "C" {
__attribute__((weak)) bool xp_book_show_hidden() { std::abort(); }
__attribute__((weak)) bool xp_book_less(const char*, const char*) { std::abort(); }
__attribute__((weak)) bool xp_book_remove_dir(const char*) { std::abort(); }
__attribute__((weak)) void xp_book_cache_failure(const char*, const char*) { std::abort(); }
__attribute__((weak)) void xp_book_cache_checked(const char*) { std::abort(); }
}

// Standalone hosts do not open protected containers. The reader oracle links the real HAL bridge.
extern "C" {
__attribute__((weak)) bool xp_content_open(void*, const uint8_t*) { std::abort(); }
__attribute__((weak)) void xp_content_close(void*) { std::abort(); }
__attribute__((weak)) void* xp_content_source(XpAppText) { std::abort(); }
__attribute__((weak)) void xp_content_release(void*) { std::abort(); }
__attribute__((weak)) void* xp_content_prepare(void*) { std::abort(); }
__attribute__((weak)) uint64_t xp_content_size64(void*) { std::abort(); }
__attribute__((weak)) bool xp_content_read(void*, uint64_t, uint8_t*, size_t) { std::abort(); }
__attribute__((weak)) bool xp_content_decrypt(const uint8_t*, bool, const uint8_t*, const uint8_t*, size_t, uint8_t*) {
  std::abort();
}
__attribute__((weak)) void xp_content_failure(XpAppText, const char*, bool) { std::abort(); }
}

// Older standalone tests supply only their own Wi-Fi leaves. Firmware and
// the full store oracle link the real String, MAC and SD operations instead.
extern "C" {
__attribute__((weak)) void xp_wifi_lock(bool file, bool take) { XP_WIFI_STORAGE.lock(file, take); }
// The standalone fixtures either ignore these diagnostics or reject every call.
__attribute__((weak)) void xp_wifi_message(bool, const char*) { XP_WIFI_STORAGE.log(0, 0, 0); }
__attribute__((weak)) void xp_wifi_loaded(size_t n) { XP_WIFI_STORAGE.log(7, n, 0); }
__attribute__((weak)) void xp_wifi_full(size_t n) { XP_WIFI_STORAGE.log(9, n, 0); }
__attribute__((weak)) void xp_wifi_oversize(size_t n) { XP_WIFI_STORAGE.log(2, n, 0); }
__attribute__((weak)) void xp_wifi_mismatch(size_t a, size_t b) { XP_WIFI_STORAGE.log(4, a, b); }
__attribute__((weak)) void xp_wifi_resave_failed() { XP_WIFI_STORAGE.log(16, 0, 0); }
__attribute__((weak)) void xp_store_init(void* p) {
  (recentDocument ? XP_RECENT_STORAGE.init : XP_WIFI_STORAGE.init)(p);
}
__attribute__((weak)) void xp_store_destroy(void* p) {
  (recentDocument ? XP_RECENT_STORAGE.destroy : XP_WIFI_STORAGE.destroy)(p);
}
__attribute__((weak)) void xp_store_mkdir() { (recentDocument ? XP_RECENT_STORAGE.mkdir : XP_WIFI_STORAGE.mkdir)(); }
__attribute__((weak)) uint8_t* xp_store_resize_text(void*, size_t) { std::abort(); }
__attribute__((weak)) bool xp_store_reserve(void*, size_t) { std::abort(); }
__attribute__((weak)) bool xp_store_append(void* p, const uint8_t* data, size_t n) {
  return (recentDocument ? XP_RECENT_STORAGE.append : XP_WIFI_STORAGE.append)(p, data, n);
}
__attribute__((weak)) const uint8_t* xp_store_key() { return XP_WIFI_STORAGE.key(); }
__attribute__((weak)) int xp_store_encode_base64(uint8_t* dst, size_t cap, size_t* n, const uint8_t* src, size_t size) {
  return XP_WIFI_STORAGE.encode(dst, cap, n, src, size);
}
__attribute__((weak)) int xp_store_decode_base64(uint8_t* dst, size_t cap, size_t* n, const uint8_t* src, size_t size) {
  return XP_WIFI_STORAGE.decode(dst, cap, n, src, size);
}
}

// Standalone hosts without native OPDS vectors must never access them.
extern "C" {
__attribute__((weak)) void xp_store_acquire(PersistableStoreBase*) { std::abort(); }
__attribute__((weak)) bool xp_store_release(PersistableStoreBase*, bool) { std::abort(); }
__attribute__((weak)) size_t XP_SERVER_LEN = 0;
__attribute__((weak)) void xp_credential_lock(uint32_t, bool) { std::abort(); }
__attribute__((weak)) void xp_credential_loaded(uint32_t, size_t, bool) { std::abort(); }
__attribute__((weak)) XpStoreBytes xp_credential_encoded(void*, void*, bool) { std::abort(); }
__attribute__((weak)) void* xp_strings_grow(void*, size_t, size_t, size_t) { std::abort(); }
__attribute__((weak)) void xp_strings_clear(void*, size_t, size_t) { std::abort(); }
__attribute__((weak)) void xp_strings_drop(void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_strings_init(void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_strings_move(void*, size_t, void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_strings_erase(void*, size_t, size_t, size_t) { std::abort(); }
__attribute__((weak)) void* xp_strings_at(void*, size_t) { std::abort(); }
__attribute__((weak)) XpStoreBytes xp_strings_read(void*, size_t) { std::abort(); }
__attribute__((weak)) void xp_strings_assign(void*, size_t, XpStoreBytes) { std::abort(); }
__attribute__((weak)) bool xp_store_exists(const char* path) {
  return recentDocument ? XP_RECENT_STORAGE.exists(reinterpret_cast<const uint8_t*>(path)) : XP_WIFI_STORAGE.exists();
}
__attribute__((weak)) XpStoreBytes xp_store_read(const char*, void* p) {
  return (recentDocument ? XP_RECENT_STORAGE.read : XP_WIFI_STORAGE.read)(p);
}
__attribute__((weak)) bool xp_store_write(const char*, void* p) {
  return (recentDocument ? XP_RECENT_STORAGE.write : XP_WIFI_STORAGE.write)(p);
}
__attribute__((weak)) void xp_store_log(uint32_t, const char*, int32_t) {
  if (!recentDocument) std::abort();
}
__attribute__((weak)) void xp_servers_resave_failed() { std::abort(); }
__attribute__((weak)) char* xp_servers_folder() { std::abort(); }
__attribute__((weak)) uint8_t* xp_servers_format() { std::abort(); }
__attribute__((weak)) void xp_servers_init_visit(void*) { std::abort(); }
__attribute__((weak)) void xp_servers_destroy_visit(void*) { std::abort(); }
__attribute__((weak)) void xp_servers_lock_visit(void*, bool) { std::abort(); }
__attribute__((weak)) void xp_servers_failed(int, bool) { std::abort(); }
}

extern "C" __attribute__((weak)) XpSettingsSpan xp_settings_save_begin(void* p, XpStoreSink* sink,
                                                                       XpStorePersistOps* file) {
  XP_SETTINGS_STORAGE.begin(p, sink, file);
  return [](void*, size_t) -> uint8_t* { return nullptr; };
}
extern "C" __attribute__((weak)) void xp_settings_save_end(void* p, bool ok) { XP_SETTINGS_STORAGE.end(p, ok); }

extern "C" __attribute__((weak)) void* xp_state_record() { std::abort(); }
extern "C" __attribute__((weak)) void* xp_state_save_begin(void*, XpStoreSink*, XpStorePersistOps*) { std::abort(); }
extern "C" __attribute__((weak)) void xp_state_save_end(void*, bool) { std::abort(); }

extern "C" __attribute__((weak)) void xp_ko_save_begin(void* p, XpStoreSink* sink, XpStorePersistOps* file) {
  XP_KO_STORAGE.begin(p, sink, file);
}
extern "C" __attribute__((weak)) void xp_ko_save_end(void* p, bool ok) { XP_KO_STORAGE.end(p, ok); }

extern "C" __attribute__((weak)) void xp_test_subscription(uint32_t, XpPluginSpan, XpPluginSpan, uint8_t) {
  std::abort();
}
extern "C" __attribute__((weak)) bool xp_web_sd_exists(const char*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_web_sd_open(XpSdFileSlot*, const char*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_web_sd_is_dir(XpSdFileSlot*) { std::abort(); }
extern "C" __attribute__((weak)) bool xp_web_sd_next(XpSdFileSlot*, XpSdFileSlot*) { std::abort(); }
extern "C" __attribute__((weak)) size_t xp_web_sd_name(XpSdFileSlot*, char*, size_t) { std::abort(); }

extern "C" {
__attribute__((weak)) void xp_secret_lock() { std::abort(); }
__attribute__((weak)) void xp_secret_unlock() { std::abort(); }
__attribute__((weak)) bool xp_secret_open(uint32_t*) { std::abort(); }
__attribute__((weak)) uint8_t xp_secret_read(uint32_t, uint8_t*, size_t*) { std::abort(); }
__attribute__((weak)) void xp_secret_random(uint8_t*) { std::abort(); }
__attribute__((weak)) bool xp_secret_write(uint32_t, const uint8_t*) { std::abort(); }
__attribute__((weak)) bool xp_secret_commit(uint32_t) { std::abort(); }
__attribute__((weak)) void xp_secret_close(uint32_t) { std::abort(); }
__attribute__((weak)) void xp_secret_unavailable() { std::abort(); }
}
