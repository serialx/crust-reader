#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "xp_ffi.h"
#include "xp_plugin.h"

// The fields of CrossPointSettings that Rust reads and writes: name, offset from
// xp_settings_record() and size in bytes. src/SettingsBoard.cpp compares
// this list with the class and xp-ui/src/settings/table/record.rs with its
// own constants. Both comparisons fail at compile time.
#define XP_SETTINGS_FIELDS(X)              \
  X(vibration, 0, 1)                       \
  X(hapticIntensity, 1, 1)                 \
  X(sleepScreen, 2, 1)                     \
  X(screenInverted, 3, 1)                  \
  X(sleepScreenCoverMode, 4, 1)            \
  X(sleepScreenCoverFilter, 5, 1)          \
  X(statusBarChapterPageCount, 6, 1)       \
  X(statusBarBookProgressPercentage, 7, 1) \
  X(statusBarProgressBar, 8, 1)            \
  X(statusBarProgressBarThickness, 9, 1)   \
  X(statusBarTitle, 10, 1)                 \
  X(statusBarBattery, 11, 1)               \
  X(xtcStatusBarMode, 12, 1)               \
  X(statusBarClock, 13, 1)                 \
  X(clockUtcOffsetQ, 14, 1)                \
  X(clockFormat, 15, 1)                    \
  X(clockTimezone, 16, 1)                  \
  X(clockDst, 17, 1)                       \
  X(clockShowInHeader, 18, 1)              \
  X(clockHasBeenSynced, 19, 1)             \
  X(extraParagraphSpacing, 20, 1)          \
  X(paragraphIndentSpaces, 21, 1)          \
  X(wordSpacing, 22, 1)                    \
  X(characterSpacing, 23, 1)               \
  X(textAntiAliasing, 24, 1)               \
  X(shortPwrBtn, 25, 1)                    \
  X(doublePwrBtn, 26, 1)                   \
  X(homeButtonTapAction, 27, 1)            \
  X(homeButtonDoubleTapAction, 28, 1)      \
  X(homeButtonLongPressAction, 29, 1)      \
  X(orientation, 30, 1)                    \
  X(frontButtonLayout, 31, 1)              \
  X(sideButtonLayout, 32, 1)               \
  X(frontButtonFollowOrientation, 33, 1)   \
  X(sideButtonFollowOrientation, 34, 1)    \
  X(frontButtonBack, 35, 1)                \
  X(frontButtonConfirm, 36, 1)             \
  X(frontButtonLeft, 37, 1)                \
  X(frontButtonRight, 38, 1)               \
  X(fontFamily, 39, 1)                     \
  X(fontPointSize, 40, 1)                  \
  X(lineSpacing, 41, 1)                    \
  X(paragraphAlignment, 42, 1)             \
  X(sleepTimeoutMinutes, 43, 1)            \
  X(refreshFrequency, 44, 1)               \
  X(hyphenationEnabled, 45, 1)             \
  X(screenMargin, 46, 1)                   \
  X(opdsDownloadFolder, 47, 64)            \
  X(opdsFilenameFormat, 111, 1)            \
  X(hideBatteryPercentage, 112, 1)         \
  X(longPressButtonBehavior, 113, 1)       \
  X(longPressMenuFunction, 114, 1)         \
  X(uiTheme, 115, 1)                       \
  X(fadingFix, 116, 1)                     \
  X(embeddedStyle, 117, 1)                 \
  X(focusReadingEnabled, 118, 1)           \
  X(readerMenuStyle, 119, 1)               \
  X(sdFontFamilyName, 120, 32)             \
  X(publisherFonts, 152, 1)                \
  X(dictionaryName, 153, 128)              \
  X(uiFontFamilyName, 281, 128)            \
  X(vocabularyHistoryEnabled, 409, 1)      \
  X(pluginsEnabled, 410, 1)                \
  X(pluginHubPromptHidden, 411, 1)         \
  X(showHiddenFiles, 412, 1)               \
  X(libraryUseMetadata, 413, 1)            \
  X(libraryRecentOpenedOnly, 414, 1)       \
  X(showFileExtensions, 415, 1)            \
  X(removeReadBooksFromRecents, 416, 1)    \
  X(moveFinishedToReadFolder, 417, 1)      \
  X(backShortToFileBrowser, 418, 1)        \
  X(imageRendering, 419, 1)                \
  X(tiltPageTurn, 420, 1)                  \
  X(touchReaderControls, 421, 1)           \
  X(pageTurnGesture, 422, 1)               \
  X(previousPageGesture, 423, 1)           \
  X(showReaderMenu, 424, 1)                \
  X(frontlightBrightness, 425, 1)          \
  X(frontlightWarmth, 426, 1)              \
  X(frontlightOn, 427, 1)                  \
  X(frontlightRestoreOnWake, 428, 1)       \
  X(slideSwitchAction, 429, 1)             \
  X(language, 430, 1)                      \
  X(keyboardLayouts, 431, 2)               \
  X(ble, 435, 268)                         \
  X(quickResumeSleepScreen, 703, 1)

// Board facts for the settings table. The names are those of
// xp-ui/src/settings/table.rs, which tests that both lists are equal.
enum XpSettingsBoard {
  // Fixed before the settings load.
  XP_SETTINGS_TOUCH,
  XP_SETTINGS_HOME_KEY,
  XP_SETTINGS_DOUBLE_CLICK,
  XP_SETTINGS_FADING_FIX,
  XP_SETTINGS_COVER_GRID,
  XP_SETTINGS_EEGO_A4,
  XP_SETTINGS_LIGHT_BUILD,
  XP_SETTINGS_WARM_BUILD,
  XP_SETTINGS_HAPTIC_BUILD,
  XP_SETTINGS_VECTOR_BUILD,
  XP_SETTINGS_SLIDE_BUILD,
  XP_SETTINGS_FRONT_KEYS,
  XP_SETTINGS_DOUBLE_IS_LIGHT,
  // Probes. Only the screens and the web page read them.
  XP_SETTINGS_LIGHT,
  XP_SETTINGS_WARM_LIGHT,
  XP_SETTINGS_SLIDE_SWITCH,
  XP_SETTINGS_TILT,
  XP_SETTINGS_CLOCK,
};

#ifdef __cplusplus
extern "C" {
#endif
// The first field of the process-wide settings object.
uint8_t* xp_settings_record();
// In XpSettingsBoard order, sampled once for this operation.
typedef struct {
  bool present[XP_SETTINGS_CLOCK + 1];
} XpSettingsProbes;
XpSettingsProbes xp_settings_board();
// The folders of the card for one xp_plugin_scan. The storage holds
// 96 pointers and belongs to C++ until the scan ends.
#ifndef ARDUINO
void xp_settings_plugins_begin(void* storage, const char* const* roots, XpPluginLocationOps*);
void xp_settings_plugins_end(void* storage);
#endif
// The dictionary folders of the card. Rust runs the scan with the given
// services, then sorts the names. After sorting, names live until delete.
void* xp_settings_folders_new(XpDictionaryRegistry* io);
size_t xp_settings_folders_count(const void* folders);
void xp_settings_folders_swap(void* folders, size_t i, size_t j);
const char* xp_settings_folder(const void* folders, size_t index);
void xp_settings_folders_delete(void* folders);
#ifdef __cplusplus
}
#endif
