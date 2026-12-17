#pragma once
#include <xp_settings.h>

// Include after the fixture's SETTINGS declaration. Record each save at the
// existing fault-injection boundary and reject the absent serialization schema.
// settings_store exercises the full schema, append and write paths.
extern "C" const XpSettingsStorage XP_SETTINGS_STORAGE = {
    [](void*, XpStoreSink* sink, XpStorePersistOps* file) {
      SETTINGS.saveToFile();
      *sink = {nullptr, [](void*, const uint8_t*, size_t) { return true; }};
      *file = {nullptr, [](void*, uint32_t) { return true; }};
    },
    [](XpSettingsValue*, size_t, XpStoreSettings*, const uint8_t**, const void**) { return SIZE_MAX; },
    [](void*, bool) {}};
