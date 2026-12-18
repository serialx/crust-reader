#include <cstddef>

#include "xp_ui_settings.h"
namespace {
constexpr size_t P = sizeof(void*);
static_assert(sizeof(XpUiSettingsRow) == 3 * P + 8);
static_assert(alignof(XpUiSettingsRow) == P);
static_assert(offsetof(XpUiSettingsRow, label) == 0);
static_assert(offsetof(XpUiSettingsRow, subtitle) == P);
static_assert(offsetof(XpUiSettingsRow, value) == 2 * P);
static_assert(offsetof(XpUiSettingsRow, icon) == 3 * P);
static_assert(offsetof(XpUiSettingsRow, toggle) == 3 * P + 4);
static_assert(offsetof(XpUiSettingsRow, checked) == 3 * P + 5);
static_assert(offsetof(XpUiSettingsRow, enabled) == 3 * P + 6);
static_assert(offsetof(XpUiSettingsRow, reserved) == 3 * P + 7);
static_assert(sizeof(XpUiSettingsResources) == 6 * P);
static_assert(alignof(XpUiSettingsResources) == P);
static_assert(offsetof(XpUiSettingsResources, context) == 0);
static_assert(offsetof(XpUiSettingsResources, row) == P);
static_assert(offsetof(XpUiSettingsResources, width) == 2 * P);
static_assert(offsetof(XpUiSettingsResources, height) == 3 * P);
static_assert(offsetof(XpUiSettingsResources, line) == 4 * P);
static_assert(offsetof(XpUiSettingsResources, count) == 5 * P);
static_assert(offsetof(XpUiSettingsResources, reserved) == 5 * P + 2);
static_assert(sizeof(XpUiSettingsLayout) == 80);
static_assert(alignof(XpUiSettingsLayout) == 4);
static_assert(offsetof(XpUiSettingsLayout, list) == 0);
static_assert(offsetof(XpUiSettingsLayout, safe) == 40);
static_assert(offsetof(XpUiSettingsLayout, small_font) == 48);
static_assert(offsetof(XpUiSettingsLayout, fixed_font) == 52);
static_assert(offsetof(XpUiSettingsLayout, help_font) == 56);
static_assert(offsetof(XpUiSettingsLayout, top_padding) == 60);
static_assert(offsetof(XpUiSettingsLayout, header_height) == 62);
static_assert(offsetof(XpUiSettingsLayout, hints_height) == 64);
static_assert(offsetof(XpUiSettingsLayout, spacing) == 66);
static_assert(offsetof(XpUiSettingsLayout, tab_height) == 68);
static_assert(offsetof(XpUiSettingsLayout, preview_height) == 70);
static_assert(offsetof(XpUiSettingsLayout, side_padding) == 72);
static_assert(offsetof(XpUiSettingsLayout, kind) == 74);
static_assert(offsetof(XpUiSettingsLayout, touch) == 75);
static_assert(offsetof(XpUiSettingsLayout, flags) == 76);
static_assert(offsetof(XpUiSettingsLayout, reserved) == 77);
static_assert(sizeof(XpUiSettingsHits) == 84);
static_assert(alignof(XpUiSettingsHits) == 4);
static_assert(offsetof(XpUiSettingsHits, first_row) == 0);
static_assert(offsetof(XpUiSettingsHits, first_index) == 8);
static_assert(offsetof(XpUiSettingsHits, disabled) == 12);
static_assert(offsetof(XpUiSettingsHits, heights) == 16);
static_assert(offsetof(XpUiSettingsHits, gap) == 80);
static_assert(offsetof(XpUiSettingsHits, count) == 82);
static_assert(offsetof(XpUiSettingsHits, uniform) == 83);
static_assert(sizeof(XpUiSettingsQuickResume) == 2);
static_assert(alignof(XpUiSettingsQuickResume) == 1);
static_assert(offsetof(XpUiSettingsQuickResume, preserve) == 0);
static_assert(offsetof(XpUiSettingsQuickResume, automatic) == 1);
static_assert(sizeof(XpUiSettingsLayouts) == 4);
static_assert(alignof(XpUiSettingsLayouts) == 2);
static_assert(offsetof(XpUiSettingsLayouts, mask) == 0);
static_assert(offsetof(XpUiSettingsLayouts, edited) == 2);
static_assert(offsetof(XpUiSettingsLayouts, reserved) == 3);
static_assert(sizeof(XpUiSettingsRemap) == 12);
static_assert(alignof(XpUiSettingsRemap) == 4);
static_assert(offsetof(XpUiSettingsRemap, error_until) == 0);
static_assert(offsetof(XpUiSettingsRemap, mapping) == 4);
static_assert(offsetof(XpUiSettingsRemap, step) == 8);
static_assert(offsetof(XpUiSettingsRemap, error) == 9);
static_assert(offsetof(XpUiSettingsRemap, exit_action) == 10);
static_assert(offsetof(XpUiSettingsRemap, reserved) == 11);
static_assert(static_cast<int>(XP_UI_SCROLL) < XP_UI_SETTINGS_RESET);
static_assert(XP_UI_SETTINGS_RESET == 4 && XP_UI_SETTINGS_COMMIT == 5 && XP_UI_SETTINGS_SAVE_VALUE == 6 &&
              XP_UI_SETTINGS_POPUP == 7 && XP_UI_SETTINGS_OPEN == 8);
}  // namespace

static_assert(XP_UI_SETTINGS_SMALL_LABELS_ON_TOUCH == 4);
