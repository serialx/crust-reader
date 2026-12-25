#pragma once

#include <xp_ui_settings.h>

#include <cstdint>

// Top-level groups on the Settings screen, in display order. End doubles as
// "no section" where one is optional.
enum class SettingsSection : uint8_t { General, Display, Reader, Controls, Library, Network, End };
static_assert(static_cast<uint8_t>(SettingsSection::General) == XP_UI_SETTINGS_SECTION_GENERAL);
static_assert(static_cast<uint8_t>(SettingsSection::Display) == XP_UI_SETTINGS_SECTION_DISPLAY);
static_assert(static_cast<uint8_t>(SettingsSection::Reader) == XP_UI_SETTINGS_SECTION_READER);
static_assert(static_cast<uint8_t>(SettingsSection::Controls) == XP_UI_SETTINGS_SECTION_CONTROLS);
static_assert(static_cast<uint8_t>(SettingsSection::Library) == XP_UI_SETTINGS_SECTION_LIBRARY);
static_assert(static_cast<uint8_t>(SettingsSection::Network) == XP_UI_SETTINGS_SECTION_NETWORK);
static_assert(static_cast<uint8_t>(SettingsSection::End) == XP_UI_SETTINGS_SECTION_COUNT);
