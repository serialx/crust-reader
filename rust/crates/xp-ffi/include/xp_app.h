#pragma once
#include <stddef.h>
#include <stdint.h>

#include "xp_hal.h"
#include "xp_ui.h"
#include "xp_ui_dictionary.h"
#include "xp_ui_utility.h"

#ifdef __cplusplus
extern "C" {
#endif

// The Home owner retains the scene, labels and each resident resource until release.
enum {
  XP_APP_HOME_BAND_REFUSED,
  XP_APP_HOME_BAND_TEXT,
  XP_APP_HOME_BAND_HEADER,
  XP_APP_HOME_BAND_RESIDENT,
  XP_APP_HOME_BAND_FOOTER
};
typedef struct {
  const char* text;
  const char* labels[4];
} XpAppHomeBandLeaf;
// Home's static service table and logical artwork operands survive activity exit.
typedef struct {
  const void* services;
  int32_t value;
  uint8_t kind;
} XpHomeSleepArt;
uint8_t xp_app_home_sleep_operand(void*, const XpUiCommand*, XpAppHomeBandLeaf*, XpHomeSleepArt*);
void* xp_app_home_navigation_take(const void* home, const void* widths);
void xp_app_home_navigation_drop(void* navigation);
void xp_native_home_band_forget(const void* home);
void xp_native_home_band_release(void*);
// Both operations require the band path and the current task's render lock.
void xp_native_book_index_complete(void);
struct PresentationRows;
struct DetachedRows;
#ifdef __cplusplus
typedef void (*XpSplashUse)(void*, PresentationRows&);
#else
typedef void (*XpSplashUse)(void*, struct PresentationRows*);
#endif
typedef bool (*XpSplashReplay)(void*, XpSplashUse, void*, struct DetachedRows*, bool);
void* xp_native_home_band_prepare(const XpUiScene*, const XpUiPaint*, void* home, void* slot, void* history,
                                  XpUiCommand* cut, XpSplashReplay, uint32_t* signature);
const void* xp_native_home_current(const void* home, XpSplashReplay expected);
bool xp_native_home_band_replay(const void* slot, uint32_t signature, const XpUiScene*, const XpUiPaint*, XpSplashUse,
                                void* context, struct DetachedRows*, bool repeat);
void xp_native_home_band_handoff(const void* slot, const void* widths, uint32_t signature);
uint8_t xp_app_home_navigation_replay(const void* navigation, const void* slot, uint32_t signature,
                                      struct DetachedRows*);
// Comparison only. The guarded source supplies the callable and its owner.
bool xp_native_restore_navigation(XpSplashReplay expectedSplash);
void xp_native_splash_publish(XpSplashReplay replay);
const uint8_t* xp_native_splash_logo(void);
// message is a terminated translation, or null to update the supplied progress bounds.
bool xp_native_popup_band(const uint8_t* message, XpUiRect* bounds, int32_t percent,
#if !FREEINK_BAND_ONLY
                          bool white,
#endif
                          const void* viewer);

// Theme/state snapshot only; no font queries or painting.
typedef struct {
  // Shared popup geometry only; no dictionary ownership or callbacks.
  XpUiDictionaryPopup layout;
  int16_t progress_height;
  uint8_t progress_outline, progress_clamp, progress_fill_black, progress_outline_black;
} XpAppPopupFacts;

// All views and sinks are synchronous. Only accepted activity pointers transfer ownership.
// Tables are immutable for the application lifetime. No callback retains a borrowed view.
typedef struct {
  const uint8_t* data;
  size_t len;
} XpAppText;
typedef uint8_t (*XpAppTextSink)(void* context, XpAppText text);
typedef struct {
  int32_t x, y;
} XpAppPoint;
typedef struct {
  XpAppText path, title, author, cover;
} XpAppBook;
typedef uint8_t (*XpAppBookSink)(void* context, const XpAppBook* book);

typedef uint8_t XpAppStatus;
enum { XP_APP_OK, XP_APP_INVALID, XP_APP_WRONG_CONTEXT = 3 };
typedef uint8_t XpAppEventResult;
enum { XP_APP_ACCEPTED, XP_APP_REJECTED, XP_APP_EVENT_OUT_OF_MEMORY, XP_APP_EVENT_INVALID };
typedef uint8_t XpAppLaunchKind;
enum {
  XP_APP_FILES,
  XP_APP_LIBRARY,
  XP_APP_OPDS,
  XP_APP_OPDS_PICKER,
  XP_APP_PLUGINS,
  XP_APP_FILE_TRANSFER,
  XP_APP_USB_DRIVE,
  XP_APP_SETTINGS,
  XP_APP_READER,
  XP_APP_BITMAP,
  XP_APP_BOOT,
  XP_APP_SLEEP,
  XP_APP_MESSAGE,
  XP_APP_CRASH,
  XP_APP_FRONTLIGHT_PANEL,
  XP_APP_NETWORK_MODE,
  XP_APP_DIALOG,
  XP_APP_KEYBOARD,
  XP_APP_WIFI,
  XP_APP_SETTINGS_SECTION,
};
typedef struct {
  XpAppText path;
  uint8_t fast_initial;
} XpAppReaderLaunch;
typedef struct {
  XpAppText text;
  uint8_t style;
  int32_t font;
} XpAppMessageLaunch;
typedef struct XpDialogLaunch XpDialogLaunch;
typedef struct XpAppKeyboardLaunch XpAppKeyboardLaunch;
typedef struct {
  XpAppLaunchKind kind;
  uint8_t from_opds;  // OPDS picker and editor retain their aborting native construction.
  union {
    XpAppText file_path;
    XpAppText bitmap_path;
    XpAppReaderLaunch reader;
    const XpAppMessageLaunch* message;  // Borrowed through xp_app_event.
    const XpDialogLaunch* dialog;
    const XpAppKeyboardLaunch* keyboard;
    uint32_t opds_server;
    uint8_t settings_section;
    uint8_t transfer_join_network;
    uint8_t sleep_from_timeout;
  } value;
} XpAppLaunch;
typedef struct {
  uint8_t menu, clean_initial;
} XpAppHomeRequest;
typedef struct {
  uint8_t forward, chapter;
} XpAppRemoteTurn;
typedef struct {
  uint32_t allow_sleep_at;
  uint8_t suppress_power, power_held;
} XpAppBootInput;
typedef uint8_t XpAppEventKind;
enum {
#ifdef XP_APP_TEST
  XP_APP_ADOPT_REPLACE,
  XP_APP_ADOPT_PUSH,
#endif
  XP_APP_POP = 2,
  XP_APP_HOME_REQUESTED,
  XP_APP_NAVIGATE,
  XP_APP_RENDER_REQUESTED,
  XP_APP_SLEEP_REQUESTED,
  XP_APP_PREPARE_SLEEP,
  XP_APP_REMOTE_CLICK,
  XP_APP_REMOTE_TURN,
  XP_APP_REMOTE_SHORTCUT,
  XP_APP_FORCED_REFRESH,
  XP_APP_INPUT_POLLED,
  XP_APP_RESET_HOME_INPUT,
  XP_APP_BOOT_INPUT_STATE,
  XP_APP_PICK_FIRMWARE = 16  // Retired Settings launches occupied 15 and 17 through 19.
};
typedef struct {
  XpAppEventKind kind;
  union {
#ifdef XP_APP_TEST
    void* adopt_replace;
    void* adopt_push;
#endif
    XpAppHomeRequest home;
    XpAppLaunch navigate;
    uint8_t render_immediate;
    uint8_t sleep_from_timeout;
    uint8_t remote_button;
    XpAppRemoteTurn remote_turn;
    uint8_t reader_menu;
    uint8_t defer_home;
    XpAppBootInput boot_input;
  } value;
} XpAppEvent;

// Borrowed application result. Valid only during synchronous delivery.
typedef struct {
  XpAppText bytes;
  const void* native_string;
} XpAppNativeText;

typedef struct {
  int32_t action;
  uint8_t orientation;
  uint8_t page_turn_option;
} XpAppMenuResult;

typedef struct {
  int32_t spine;
  XpAppText anchor;
} XpAppChapterResult;

typedef struct {
  int32_t spine;
  int32_t page;
  int32_t pages;
  XpAppText xpath;
  float percentage;
  uint32_t offset;
  uint8_t has_saved_progress;
  uint8_t has_offset;
} XpAppProgressResult;

typedef struct {
  XpAppNativeText text;
  uint16_t start_page_offset;
  uint16_t end_page_offset;
  uint16_t start_word;
  uint16_t end_word;
  uint16_t word_count;
  uint32_t start_offset;
  uint32_t end_offset;
  uint8_t action;
  uint8_t cursor_at_start;
} XpAppClipResult;

typedef struct {
  XpAppText ssid;
  XpAppText ip;
  uint8_t connected;
} XpAppWifiResult;

typedef union {
  XpAppMenuResult menu;
  XpAppChapterResult chapter;
  XpAppProgressResult progress;
  XpAppClipResult clipping;
  XpAppWifiResult wifi;
  XpAppText text;
  int32_t signed_value;
  uint32_t unsigned_value;
} XpAppResultPayload;

// Stable tags for the borrowed native result variant.
enum {
  XP_APP_RESULT_NONE = 0,
  XP_APP_RESULT_WIFI = 1,
  XP_APP_RESULT_KEYBOARD = 2,
  XP_APP_RESULT_MENU = 3,
  XP_APP_RESULT_CHAPTER = 4,
  XP_APP_RESULT_PERCENT = 5,
  XP_APP_RESULT_INTERVAL = 6,
  XP_APP_RESULT_PAGE = 7,
  XP_APP_RESULT_CLIPPING = 8,
  XP_APP_RESULT_PROGRESS = 9,
  XP_APP_RESULT_NETWORK_MODE = 10,
  XP_APP_RESULT_FOOTNOTE = 11,
  XP_APP_RESULT_FILE_PATH = 12,
  XP_APP_RESULT_COUNT = 13
};
typedef struct XpAppResultView {
  const void* original;
  XpAppResultPayload value;
  uint8_t kind;
  uint8_t cancelled;
} XpAppResultView;

// The native result slot is borrowed only during this synchronous continuation.
// It must run exactly once; it may destroy the child and enqueue navigation.
typedef void (*XpAppResultSink)(void* context, const XpAppResultView* result);
typedef struct {
  uint8_t reader_type;
  char title[64];
  // progress_percent is 0-100; EPUB uses last known session percent on read failure, initially 0.
  int32_t spine, current_page, total_pages, progress_percent, end_progress_percent;
} XpAppScreenshot;
// All screenshot loans are synchronous under the render lock. The source
// outlives both the file (including row scratch) and the later feedback frame.
typedef struct {
  void* native;
  const uint8_t* buffer;
  uint16_t width, height;
  uint8_t orientation;
} XpScreenshotPixels;
typedef bool (*XpScreenshotCapture)(void*, const XpScreenshotPixels*);
typedef bool (*XpScreenshotEncode)(void*, void* file, uint16_t chunk_rows);
typedef void (*XpScreenshotFlash)(void*, void* frame);
typedef void (*XpAppScreenshotSink)(void* context, const XpAppScreenshot* info);
typedef struct {
  uint32_t visit, painted_visit;
  uint8_t current_kind, pending, reader_in_stack, foreground_reader, remote_context;
  uint8_t foreground_home_shown, prevent_sleep, exclusive_storage;
} XpAppFacts;
typedef struct {
  uint8_t kind, reader, remote_input, prevent_sleep, exclusive_storage, skip_delay, input_over_page;
} XpAppLegacyFacts;

// The token borrows the existing C++ RenderLock and power scope for one render call.
typedef struct {
  void* lock;
} XpAppRenderToken;
#ifdef XP_APP_TEST
typedef struct {
  void* (*create)(const XpAppLaunch* launch);
  void (*destroy)(void* activity);
  void (*enter)(void* activity);
  void (*loop)(void* activity);
  void (*exit)(void* activity);
  void (*render)(void* activity, XpAppRenderToken* token);
  XpAppLegacyFacts (*facts)(const void* activity, uint8_t delay, uint8_t input);
  void (*with_result)(void* activity, XpAppResultSink sink, void* context);
  void (*deliver_result)(void* parent, const void* result);
  uint8_t (*home_gesture)(void* activity);
  uint8_t (*forced_refresh)(void* activity);
  uint8_t (*reader_turn)(void* activity, uint8_t forward, uint8_t chapter);
  void (*screenshot_info)(const void* activity, XpAppScreenshotSink sink, void* context);
} XpAppLegacy;
#endif

// Manager compatibility retires with the last native screen; mapping stays native.
typedef struct {
  XpAppFacts (*activity_facts)(void);
  uint8_t (*home_action)(void);
  void (*screenshot_info)(XpAppScreenshotSink sink, void* context);
} XpAppCompatibility;

// Snapshot flags select driver, Home keys, or activity fields; other fields are zero.
typedef struct {
  XpUiInput input;
  uint32_t power_held_ms;
  uint8_t power_physical, power_released, power_held, physical_down;
  uint8_t any_pressed, any_released, touch_activity;
  uint8_t home_key_pressed, home_key_tapped, home_key_long_pressed, has_home_key;
  uint8_t has_switch, switch_on, usb_changed;
  uint8_t home_gesture, light_panel_gesture, status_bar_tap;
  uint8_t suppressed_release, cpu_hold, shared_confirm_release;
  int8_t front_pressed;  // Physical + full query only. -1 if no debounced edge.
} XpAppMappedSnapshot;
typedef struct {
  uint32_t power_duration, sleep_minutes, idle_power_saving;
  uint8_t home_tap, home_double, home_long, short_power, double_power;
  uint8_t slide_action, tilt, reader_orientation, fading_fix;
  uint8_t screen_inverted, touch_reader, frontlight_on, can_double_power, is_papermono;
} XpAppSettings;
typedef struct {
  int32_t width, height, orientation;
  uint8_t frame_available, uc8253;
} XpAppDisplayGeometry;
typedef struct {
  uint32_t visit;
  uint8_t where, page_shown, storage_busy, wifi_on;
} XpAppBleScene;
typedef struct {
  uint8_t plugins, opds, library_metadata, grid;
} XpAppHomeSettings;
typedef struct {
  XpUiRect screen, content, safe;
  int32_t title_font, small_font, tiny_font, body_font;
  int16_t top_padding, header_height, home_top, tile_height, cover_height;
  int16_t side_padding, spacing, menu_top, menu_height, menu_gap, hints_height;
  int16_t scroll_width, scroll_offset, header_side, battery_height, corner;
  int16_t tab_height, tab_height_pct, tab_width_pct, tab_offset;
  uint8_t theme, continue_in_menu, columns, touch, body_bold, inverted;
} XpAppTheme;
typedef struct {
  int32_t width, height;
  uint8_t valid, one_bit;
  uint16_t row_bytes;  // Padded file row, at most 2048 BGRA pixels.
} XpAppBitmapInfo;
typedef uint8_t XpAppMemoryDomain;
enum { XP_APP_MEMORY_DEFAULT, XP_APP_MEMORY_PSRAM_ONLY };
typedef uint8_t XpAppBookKind;
enum { XP_APP_BOOK_REFLOWABLE, XP_APP_BOOK_XTC };

#ifdef XP_APP_TEST
typedef XpAppText (*XpAppTranslate)(uint16_t string_id);
#else
typedef uint8_t (*XpAppLanguage)(void);
#endif
typedef struct {
  XpAppHomeSettings (*settings_snapshot)(void);
#ifdef XP_APP_TEST
  uint8_t (*recents_visit)(XpAppBookSink sink, void* context);
#endif
  uint8_t (*recent_missing)(XpAppText path);
#ifdef XP_APP_TEST
  void (*recent_update)(const XpAppBook* book);
#endif
  uint32_t (*opds_count)(void);
  // Null lends uninitialized XTC storage and static XpHomeXtcLeaves. Pass it back after Rust drops the owner.
  void* (*xtc_storage)(void* release, void** owner, const void** leaves);
  void* (*library_open)(void);
  // Read the 64-byte header and return the file byte count, or zero on failure.
  uint64_t (*library_count)(void* library, uint8_t* header);
  uint8_t (*library_row)(void* library, uint32_t offset, uint8_t* bytes, size_t length);
  void (*library_close)(void* library, uint8_t rejection);
  const XpLibraryServices* (*library_rebuild)(void* storage, uint8_t** dirty, const XpLibraryStats* summary);
  void* (*book_open)(XpAppBookKind kind, XpAppText path);
  // Borrowed until the next book operation. The flag selects the PSRAM text-cover check.
  XpAppText (*book_cache)(void* book, uint8_t* check_companion);
  void (*book_close)(void* book);
  uint8_t (*path_exists)(XpAppText path);
  uint8_t (*thumbnail_path)(XpAppText base, int32_t height, XpAppTextSink sink, void* context);
  void* (*bitmap_open)(XpAppText path);
  XpAppBitmapInfo (*bitmap_info)(void* bitmap);
  void (*bitmap_close)(void* bitmap);
  // Exactly one output is non-null and writable for this call.
  void (*theme_snapshot)(XpAppTheme* theme, XpUiUtilityFacts* utility);
#ifdef XP_APP_TEST
  XpAppTranslate translate;
#else
  XpAppLanguage language;
#endif
#ifdef XP_APP_TEST
  void (*header_draw)(XpUiRect rect, XpAppText title, XpAppText subtitle, uint8_t kind);
  void (*footer_draw)(const XpAppText labels[4]);
  // Fixture-only callbacks (HOST-RETIRE); shipping composes directly in Rust.
  XpUiRect (*popup_draw)(XpAppText text);
  void (*popup_progress)(XpUiRect rect, int32_t percent);
#else
  void (*popup_facts)(XpAppPopupFacts* facts);
#endif
  void (*icon_draw)(uint8_t icon, XpUiRect rect);
#ifdef XP_APP_TEST
  void (*text_draw)(const XpUiCommand* command, XpUiRect clip, XpAppText text);
  int32_t (*text_width)(XpAppText text, int32_t font, uint8_t style);
  int32_t (*line_height)(int32_t font);
#endif
  size_t (*region_size)(XpUiRect rect);
  uint8_t (*region_read)(XpUiRect rect, uint8_t* data, size_t capacity);
  uint8_t (*region_write)(XpUiRect rect, const uint8_t* data, size_t capacity);
  void (*rounded_mask)(XpUiRect rect, uint8_t radius, uint8_t paint);
  void (*polygon_draw)(const XpAppPoint* points, uint8_t count, uint8_t paint);
#ifdef XP_APP_TEST
#include "../../../../test/ui_runtime/scene_paint_oracle.inc"
#endif
  void (*refresh)(uint8_t refresh);
#ifndef XP_APP_TEST
  bool (*screenshot_file)(const void* source, void* context, XpScreenshotEncode encode);
  bool (*screenshot_write)(void* file, const uint8_t* bytes, size_t size);
  const uint8_t* (*screenshot_chunk)(const void* file, uint16_t first, uint16_t count);
  bool (*screenshot_feedback)(void* source, void* context, XpScreenshotFlash flash);
  void (*screenshot_restore)(void* frame);
#endif
  uint8_t* (*buffer_allocate)(XpAppMemoryDomain domain, size_t bytes);
  void (*buffer_release)(XpAppMemoryDomain domain, uint8_t* data);
  // Immutable process-lifetime registry slot supplied by the renderer context.
  const void* const* font_owner;
} XpAppResources;

// Ordered phases: POLL, FEEDBACK, FINISH. Only POLL returns a sample; the others return zero.
typedef enum { XP_APP_INPUT_POLL, XP_APP_INPUT_FEEDBACK, XP_APP_INPUT_FINISH } XpAppInputPhase;
// Restart phases retain the existing reader RTC target and live-light bit.
typedef enum { XP_APP_BLE_RESTART_ALLOWED, XP_APP_BLE_RESTART_ARM, XP_APP_BLE_RESTART_EXECUTE } XpAppBleRestartPhase;
// Nine fixture fields in seven guarded blocks below are HOST-RETIRE debt.
typedef struct {
// Fixture-only alternative (HOST-RETIRE); absent from firmware.
#ifdef XP_APP_TEST
  void (*input_mapped_snapshot)(uint8_t poll, uint8_t full, uint8_t consume_release, XpAppMappedSnapshot* frame);
  void (*input_shared_power_mode)(uint8_t enabled);
  void (*input_power_confirm)(uint8_t enabled);
#else
  // Queries the current frame only; Home action belongs to the calling Rust owner.
  void (*input_mapped_query)(uint8_t physical, uint8_t full, uint8_t consume_release, uint8_t home,
                             XpAppMappedSnapshot* frame);
  XpHalInputPoll (*input_poll)(uint8_t phase, uint8_t shared_power);
  void (*input_power_suppressed)(uint8_t suppressed);
#endif
  uint8_t (*input_remote_click)(uint8_t button);
  void (*loop_settings)(XpAppSettings* settings);
  XpAppDisplayGeometry (*display_geometry)(void);
  void (*header_back_clear)(void);
  uint32_t (*now_ms)(void);
  void (*delay_ms)(uint32_t ms);
// Fixture-only alternative (HOST-RETIRE); absent from firmware.
#ifdef XP_APP_TEST
  void (*idle_wait)(uint32_t max_ms, uint32_t slice_ms);
#else
  void (*raw_input_sample)(XpHalRawInput* out);
#endif
  void (*yield_task)(void);
// Fixture-only alternative (HOST-RETIRE); absent from firmware.
#ifdef XP_APP_TEST
  void (*power_saving)(uint8_t enabled);
#else
  void (*power_context)(XpHalPowerContext* out);
#endif
// Fixture-only alternative (HOST-RETIRE); absent from firmware.
#ifdef XP_APP_TEST
  uint8_t (*tilt_update)(uint8_t enabled, uint8_t orientation, uint8_t reader);
#else
  void (*tilt_context)(XpHalTiltContext* out);
#endif
  uint8_t (*battery_capacity_step)(void);
#ifdef XP_APP_TEST
  void (*fading_fix)(uint8_t enabled);
#else
  void (*display_poll)(uint8_t fading_fix, uint8_t idle_due);
#endif
  void (*memory_diagnostic)(void);
  uint8_t (*console_service)(uint8_t pending_screenshot);
#ifdef XP_APP_TEST
  // Legacy app fixtures observe the metadata handoff.
  void (*screenshot)(const XpAppScreenshot* info);
#else
  void (*screenshot_source)(const XpAppScreenshot* info, bool bands, void* context, XpScreenshotCapture capture);
#endif
  void (*touch_feedback)(uint8_t long_press);
  uint8_t (*frontlight_present)(void);
// Fixture-only alternative (HOST-RETIRE); absent from firmware.
#ifdef XP_APP_TEST
  uint8_t (*frontlight_state)(void);
#else
  XpHalLight* (*light_state)(void);
#endif
// Fixture-only alternative (HOST-RETIRE); absent from firmware.
#ifdef XP_APP_TEST
  void (*frontlight_set)(uint8_t enabled);
#else
  void (*light_output)(uint8_t brightness);
#endif
  void (*settings_save)(const XpAppSettings* settings);
#ifdef XP_APP_TEST
  // Fixture-only alternatives (HOST-RETIRE); absent from firmware.
  uint8_t (*ble_tick)(const XpAppBleScene* scene);
  uint8_t (*ble_before_screen_change)(uint8_t reader);
#else
  uint8_t (*wifi_active)(void);
  // ALLOWED is read-only; ARM uses light_on; EXECUTE requests the physical reset.
  uint8_t (*ble_restart)(uint8_t phase, uint8_t light_on);
#endif
  // Begin constructs one word for the lock and network. Optional Join reports success,
  // BeforeSave updates state, BeforeSync paints and joins, Finish uploads and consumes the word.
  bool (*sleep_enter)(bool from_timeout, uintptr_t* entry, uint8_t phase);
  void (*diagnostic)(uint8_t event, uint32_t first, uint32_t second);
  void* (*render_lock)(void);
  void* (*render_try_lock)(void);
  void (*render_unlock)(void* lock);
  void (*model_lock)(void);
  void (*model_unlock)(void);
  void (*notify_render)(void);
  uint8_t (*render_owned_by_current_task_retire_p18)(void);
} XpAppRuntime;
struct XpEpubLeaves;
typedef struct {
#ifdef XP_APP_TEST
  const XpAppLegacy* legacy;
#endif
  const XpAppResources* resources;
  const XpAppRuntime* runtime;
  const struct XpEpubLeaves* epub;
} XpAppPlatform;

XpAppStatus xp_app_init(const XpAppPlatform* platform, XpAppCompatibility* compatibility);
typedef struct XpDefinitionNativeTransfer XpDefinitionNativeTransfer;
// Synchronous native title/text move; no transfer pointer is retained.
uint8_t xp_app_definition_open_native(XpDefinitionNativeTransfer* transfer);
void xp_app_loop(void);
void xp_app_render(XpAppRenderToken* token);
typedef struct XpSleepCover {
  bool cropped;
  bool original;
  bool generated;
} XpSleepCover;
XpAppEventResult xp_app_event(const XpAppEvent* event);

#ifdef __cplusplus
}
static_assert(sizeof(XpAppText) == 2 * sizeof(void*));
static_assert(offsetof(XpAppText, len) == sizeof(void*));
static_assert(sizeof(XpAppPoint) == 8);
static_assert(sizeof(XpAppBook) == 8 * sizeof(void*));
#ifdef XP_APP_TEST
static_assert(sizeof(XpAppLegacy) == 13 * sizeof(void*));
#endif
static_assert(sizeof(XpAppCompatibility) == 3 * sizeof(void*));
#ifdef XP_APP_TEST
static_assert(sizeof(XpAppResources) == 39 * sizeof(void*));
#else
static_assert(sizeof(XpAppResources) == 35 * sizeof(void*));
#endif
static_assert(sizeof(XpHalRawInput) == 12);
static_assert(offsetof(XpHalRawInput, auxiliary) == 1);
static_assert(offsetof(XpHalRawInput, first) == 4);
static_assert(offsetof(XpHalRawInput, second) == 8);
static_assert(sizeof(XpHalPowerContext) == sizeof(void*) + sizeof(XpHalPowerServices));
static_assert(sizeof(XpHalTiltContext) == sizeof(void*) + sizeof(XpHalTiltServices));
static_assert(sizeof(XpAppRuntime) == 34 * sizeof(void*));
static_assert(offsetof(XpAppRuntime, render_owned_by_current_task_retire_p18) == 33 * sizeof(void*));
static_assert(offsetof(XpAppEvent, kind) == 0);
static_assert(sizeof(XpAppSettings) == 28);
static_assert(sizeof(XpAppDisplayGeometry) == 16);
static_assert(sizeof(XpAppBleScene) == 8);
static_assert(sizeof(XpAppHomeSettings) == 4);
static_assert(sizeof(XpAppBitmapInfo) == 12);
#endif

#ifdef __cplusplus
#define XP_APP_RESULT_ASSERT(condition, message) static_assert(condition, message)
#else
#define XP_APP_RESULT_ASSERT(condition, message) _Static_assert(condition, message)
#endif
XP_APP_RESULT_ASSERT(sizeof(XpAppNativeText) == 3 * sizeof(void*), "XpAppNativeText size");
XP_APP_RESULT_ASSERT(offsetof(XpAppNativeText, native_string) == 2 * sizeof(void*), "XpAppNativeText.native_string");
XP_APP_RESULT_ASSERT(sizeof(XpAppMenuResult) == 8, "XpAppMenuResult size");
XP_APP_RESULT_ASSERT(offsetof(XpAppMenuResult, action) == 0, "XpAppMenuResult.action");
XP_APP_RESULT_ASSERT(offsetof(XpAppMenuResult, orientation) == 4, "XpAppMenuResult.orientation");
XP_APP_RESULT_ASSERT(offsetof(XpAppMenuResult, page_turn_option) == 5, "XpAppMenuResult.page_turn_option");
XP_APP_RESULT_ASSERT(sizeof(XpAppChapterResult) == 3 * sizeof(void*), "XpAppChapterResult size");
XP_APP_RESULT_ASSERT(offsetof(XpAppChapterResult, anchor) == sizeof(void*), "XpAppChapterResult.anchor");
XP_APP_RESULT_ASSERT(sizeof(XpAppProgressResult) == 16 + 4 * sizeof(void*), "XpAppProgressResult size");
XP_APP_RESULT_ASSERT(offsetof(XpAppProgressResult, xpath) == 8 + sizeof(void*), "XpAppProgressResult.xpath");
XP_APP_RESULT_ASSERT(offsetof(XpAppProgressResult, percentage) == 8 + 3 * sizeof(void*),
                     "XpAppProgressResult.percentage");
XP_APP_RESULT_ASSERT(offsetof(XpAppProgressResult, offset) == 12 + 3 * sizeof(void*), "XpAppProgressResult.offset");
XP_APP_RESULT_ASSERT(offsetof(XpAppProgressResult, has_saved_progress) == 16 + 3 * sizeof(void*),
                     "XpAppProgressResult.has_saved_progress");
XP_APP_RESULT_ASSERT(offsetof(XpAppProgressResult, has_offset) == 17 + 3 * sizeof(void*),
                     "XpAppProgressResult.has_offset");
XP_APP_RESULT_ASSERT(sizeof(XpAppClipResult) == 24 + 3 * sizeof(void*), "XpAppClipResult size");
XP_APP_RESULT_ASSERT(offsetof(XpAppClipResult, start_page_offset) == 3 * sizeof(void*),
                     "XpAppClipResult.start_page_offset");
XP_APP_RESULT_ASSERT(offsetof(XpAppClipResult, start_offset) == 12 + 3 * sizeof(void*), "XpAppClipResult.start_offset");
XP_APP_RESULT_ASSERT(offsetof(XpAppClipResult, end_offset) == 16 + 3 * sizeof(void*), "XpAppClipResult.end_offset");
XP_APP_RESULT_ASSERT(offsetof(XpAppClipResult, action) == 20 + 3 * sizeof(void*), "XpAppClipResult.action");
XP_APP_RESULT_ASSERT(sizeof(XpAppWifiResult) == 5 * sizeof(void*), "XpAppWifiResult size");
XP_APP_RESULT_ASSERT(offsetof(XpAppWifiResult, connected) == 4 * sizeof(void*), "XpAppWifiResult.connected");
XP_APP_RESULT_ASSERT(sizeof(XpAppResultPayload) == sizeof(XpAppClipResult), "XpAppResultPayload size");
XP_APP_RESULT_ASSERT(sizeof(XpAppResultView) == 24 + 5 * sizeof(void*), "XpAppResultView size");
XP_APP_RESULT_ASSERT(offsetof(XpAppResultView, original) == 0, "XpAppResultView.original");
XP_APP_RESULT_ASSERT(offsetof(XpAppResultView, value) == sizeof(void*), "XpAppResultView.value");
XP_APP_RESULT_ASSERT(offsetof(XpAppResultView, kind) == sizeof(void*) + sizeof(XpAppResultPayload),
                     "XpAppResultView.kind");
XP_APP_RESULT_ASSERT(offsetof(XpAppResultView, cancelled) == 1 + sizeof(void*) + sizeof(XpAppResultPayload),
                     "XpAppResultView.cancelled");
#ifdef XP_APP_TEST
XP_APP_RESULT_ASSERT(sizeof(XpAppPlatform) == 4 * sizeof(void*), "XpAppPlatform size");
XP_APP_RESULT_ASSERT(offsetof(XpAppPlatform, epub) == 3 * sizeof(void*), "XpAppPlatform.epub");
#else
XP_APP_RESULT_ASSERT(sizeof(XpAppPlatform) == 3 * sizeof(void*), "XpAppPlatform size");
XP_APP_RESULT_ASSERT(offsetof(XpAppPlatform, epub) == 2 * sizeof(void*), "XpAppPlatform.epub");
#endif
#undef XP_APP_RESULT_ASSERT
