// What the settings table in Rust (xp-ui/src/settings/table.rs) needs from this
// build and this board.
#include <BoardConfig.h>
#include <HalClock.h>
#include <HalFrontlight.h>
#include <HalGPIO.h>
#include <HalTiltSensor.h>
#include <VectorFontSupport.h>
#include <xp_section.h>
#include <xp_settings_table.h>

#include <cstddef>
#include <iterator>
#include <memory>
#include <new>
#include <vector>

#include "CrossPointSettings.h"
#include "components/UITheme.h"
#include "util/DictionaryRegistry.h"
#include "util/PluginLocations.h"

// The class is not standard layout, but it has no virtual base, so its fields
// have fixed offsets.
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Winvalid-offsetof"
#define XP_CHECK_FIELD(field, offset, size)                                                                \
  static_assert(offsetof(CrossPointSettings, field) - offsetof(CrossPointSettings, vibration) == offset && \
                sizeof(CrossPointSettings::field) == size);
XP_SETTINGS_FIELDS(XP_CHECK_FIELD)
#undef XP_CHECK_FIELD
#pragma GCC diagnostic pop
static_assert(sizeof(CrossPointSettings::dictionaryName) >= DictionaryRegistry::MAX_NAME_BYTES,
              "dictionaryName must hold any folder name DictionaryRegistry lists");

static_assert(CrossPointSettings::CLOCK_DST_AUTO == 0 && CrossPointSettings::CLOCK_DST_ON == 1);
void xp_settings_set_timezone(const char* rule) { halClock.setTimezone(rule); }

uint8_t* xp_settings_record() { return &SETTINGS.vibration; }

uint32_t xp_settings_board() {
  const bool facts[] = {
      BoardConfig::hasTouch(),
      BoardConfig::hasHomeKey(),
      CrossPointSettings::hasPowerDoubleClick(),
      CrossPointSettings::fadingFixSupported(),
      UITheme::supportsCoverGrid(),
      BoardConfig::isEegoA4(),
      FREEINK_CAP_FRONTLIGHT != 0,
      FREEINK_CAP_WARMLIGHT != 0,
      FREEINK_CAP_HAPTIC != 0,
      CROSSPOINT_VECTOR_FONTS != 0,
      FREEINK_DEVICE_PICCO != 0,
      BoardConfig::hasHorizontalKeys(),
      CrossPointSettings::defaultDoublePwrBtn() == CrossPointSettings::PWR_FRONTLIGHT,
      Frontlight.present(),
      Frontlight.hasColorTemperature(),
      gpio.hasToggleSwitch(),
      halTiltSensor.isAvailable(),
      halClock.isAvailable(),
  };
  static_assert(std::size(facts) == XP_SETTINGS_CLOCK + 1);
  uint32_t bits = 0;
  for (size_t i = 0; i < std::size(facts); ++i) bits |= uint32_t{facts[i]} << i;
  return bits;
}

void xp_settings_plugins_begin(void* storage, const char* const* roots, XpPluginLocationOps* ops) {
  PluginLocations::beginScan(storage, roots, ops);
}
void xp_settings_plugins_end(void* storage) {
  PluginLocations::finishScan(storage);
  std::destroy_at(static_cast<std::vector<PluginLocations::Entry>*>(storage));
}

namespace {
struct Folders {
  DictionaryRegistry::Context registry;
  std::vector<DictionaryEntry> entries;
};
}  // namespace
void* xp_settings_folders_new(XpDictionaryRegistry* io) {
  auto* folders = new (std::nothrow) Folders;
  if (folders) {
    folders->entries.reserve(8);
    folders->registry.output = &folders->entries;
    *io = DictionaryRegistry::services(folders->registry);
  }
  return folders;
}
size_t xp_settings_folders_sort(void* folders) {
  auto& entries = static_cast<Folders*>(folders)->entries;
  DictionaryRegistry::sortByName(entries);
  return entries.size();
}
const char* xp_settings_folder(const void* folders, size_t index) {
  return static_cast<const Folders*>(folders)->entries[index].name.c_str();
}
void xp_settings_folders_delete(void* folders) { delete static_cast<Folders*>(folders); }
