#pragma once
#include "xp_ui_settings.h"
#include "xp_ui_utility.h"
#ifdef __cplusplus
extern "C" {
#endif

// Fills the shared facts and the settings-only metrics. Rust completes the list style.
void xp_settings_shell_metrics(XpUiUtilityFacts* facts, XpUiSettingsLayout* layout);
void xp_settings_shell_theme_reload(bool change);

#ifdef __cplusplus
}
#endif
