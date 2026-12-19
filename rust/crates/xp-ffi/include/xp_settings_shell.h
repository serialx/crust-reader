#pragma once
#include "xp_ui_settings.h"
#include "xp_ui_utility.h"
#ifdef __cplusplus
extern "C" {
#endif

// Synchronous physical leaves; descriptors and terminated title text are borrowed
// only for the call. The caller serializes drawing with the existing RenderLock.
// Fills the shared facts and the settings-only metrics. Rust completes the list style.
void xp_settings_shell_metrics(XpUiUtilityFacts* facts, XpUiSettingsLayout* layout);
// Paint the themed header with version text.
void xp_settings_shell_paint(const XpUiCommand* command, const char* title);
void xp_settings_shell_theme_reload(bool change);

#ifdef __cplusplus
}
#endif
