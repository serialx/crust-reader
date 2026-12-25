// Prints the settings table of the pinned parent for one board family. The
// Rust table must print the same text (rust/crates/xp-ui/tests/settings_table.rs).
#include <algorithm>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <iterator>
#include <new>

#include "SettingsList.h"
#include "xp_section.h"
#include "xp_web.h"

std::mutex storeMutex;
uintptr_t xp_sd_catalog_query(const XpLoadedFonts*, const XpSdCatalogQuery*, XpSdCatalogView*) { abort(); }

namespace {
#include "ActivityParts.inc"
}  // namespace

struct WebSchema {
  std::vector<SettingInfo> settings;
};
WebSchema& config(void* p) { return *static_cast<WebSchema*>(p); }
XpWebText view(const char* s) { return {reinterpret_cast<const uint8_t*>(s), s ? strlen(s) : 0}; }
XpWebText view(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
std::string copy(XpWebText s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
#include "WebParts.inc"

bool CrossPointSettings::fadingFixSupported() {
  const auto board = BoardConfig::ACTIVE.board;
  return board == BoardConfig::Board::XteinkX4 || board == BoardConfig::Board::XteinkX3 ||
         board == BoardConfig::Board::XteinkX3Uc8279;
}
bool CrossPointSettings::hasPowerDoubleClick() {
  return BoardConfig::ACTIVE.inputStyle != BoardConfig::InputStyle::DigitalConfirmPowerHold;
}
uint8_t CrossPointSettings::defaultDoublePwrBtn() {
  return (BoardConfig::isX4Pro() || BoardConfig::isEegoA4()) ? PWR_FRONTLIGHT : IGNORE;
}

static const char* const NAMES[] = {
#include "names.inc"
};
static constexpr size_t RECORD = 704;
static uint8_t* record() { return &SETTINGS.vibration; }
static const char* name(uint16_t id) { return NAMES[id]; }

static std::string out;
template <typename... T>
static void line(const char* format, T... values) {
  char text[256];
  const int n = snprintf(text, sizeof(text), format, values...);
  if (n < 0 || static_cast<size_t>(n) >= sizeof(text)) abort();
  out.append(text, n);
}
static uint64_t hash(const void* data, size_t n) {
  uint64_t h = 0xcbf29ce484222325u;
  for (size_t i = 0; i < n; ++i) h = (h ^ static_cast<const uint8_t*>(data)[i]) * 0x100000001b3u;
  return h;
}
static bool files, grid;

static void store() {
  struct Lists {
    std::string text[2];
    unsigned at = 0;
  } lists;
  // Loading walks the base list and saving walks the stored list.
  const auto visit = [](void* p, SettingInfo& s) {
    if (!s.key || (!s.valuePtr && !s.stringOffset)) return;
    if (s.obfuscated) abort();
    auto& to = *static_cast<Lists*>(p);
    const auto* field = s.valuePtr ? &(SETTINGS.*s.valuePtr) : reinterpret_cast<uint8_t*>(&SETTINGS) + s.stringOffset;
    const unsigned max = s.type == SettingType::ENUM     ? s.enumLabels().size()
                         : s.type == SettingType::TOGGLE ? 2
                         : s.valuePtr                    ? s.valueRange.max
                                                         : s.stringMaxLen;
    char text[128];
    snprintf(text, sizeof(text), "store %s %d %s %u %u\n", s.key, static_cast<int>(field - record()),
             s.type == SettingType::TOGGLE  ? "toggle"
             : s.type == SettingType::ENUM  ? "enum"
             : s.type == SettingType::VALUE ? "value"
                                            : "text",
             s.valueRange.min, max);
    to.text[to.at] += text;
  };
  forEachStoredSetting(visit, &lists);
  lists.at = 1;
  forEachBaseSetting(visit, &lists);
  if (lists.text[0] != lists.text[1]) abort();
  out += lists.text[0];
}

static void screen() {
  XpSectionSchema schema;
  auto* owner = static_cast<Schema*>(openSchema(nullptr));
  if (files) owner->dictionaries = {{"de", ""}, {"english", ""}};
  if (!collectSchema(owner, &schema)) abort();
  unsigned caps = capabilities();
  // A Picco build has only the Picco. The grid changes the board of every build.
  if (grid) caps = (caps & ~4u) | (FREEINK_DEVICE_PICCO ? 4 : 0);
  line("caps %u\n", caps);
  for (size_t i = 0; i < schema.count; ++i) {
    const auto& d = schema.descriptors[i];
    const auto& f = schema.fields[i];
    line("screen %s %u %u %u %u %u %u %d %u %u %u", name(f.name), d.category, d.field, d.text, d.control, d.theme,
         f.kind, f.value ? static_cast<int>(f.value - record()) : -1, f.minimum, f.maximum, f.step);
    for (unsigned j = 0; j < f.count; ++j)
      line(" %s=%u", name(f.labels[j]), f.codeOffset ? schema.codes[f.codeOffset + j] : j);
    out += '\n';
  }
  delete owner;
}

static void prefill() {
  memset(record(), 0, RECORD);
  auto& s = SETTINGS;
  s.fontFamily = 7;
  s.fontPointSize = 14;
  strcpy(s.sdFontFamilyName, "An older family name");
  strcpy(s.dictionaryName, "an older dictionary");
  strcpy(s.opdsDownloadFolder, "/older/folder");
}

static const std::string LONG_FAMILY(40, 'f');

static void web(bool deep) {
  XpSdName names[3]{};
  const char* families[] = {"Alpha", "Beta Font", LONG_FAMILY.c_str()};
  for (int i = 0; i < 3; ++i) {
    names[i].text.heap = families[i];
    names[i].length = strlen(families[i]);
    names[i].capacity = 64;
  }
  XpSdChoices choices{};
  choices.names = names;
  choices.stride = sizeof(names[0]);
  choices.count = files ? 3 : 0;
  for (int size : files ? std::vector<int>{10, 12, 15} : std::vector<int>{12, 14, 16, 18})
    choices.sizes[0] |= 1u << size;
  std::vector<DictionaryEntry> dictionaries;
  if (files) dictionaries = {{"de", ""}, {"english", ""}, {std::string(127, 'd'), ""}};
  WebSchema schema;
  forEachSetting<false>(
      "Noto", "None", nullptr, &dictionaries, [](const char*) { return true; },
      [&](SettingInfo& s) { schema.settings.push_back(std::move(s)); }, &choices);
  for (size_t i = 0; i < schema.settings.size(); ++i) {
    XpWebSetting s;
    uint16_t ids[2];
    xp_web_setting(&schema, i, false, &s, ids);
    const std::string key = copy(s.key);
    line("web %s %s %s %u %u %u %u %u %d %d %d", key.c_str(), name(ids[0]), name(ids[1]), s.kind, s.hidden,
         s.obfuscated, s.off_on, static_cast<unsigned>(s.string_capacity), s.min, s.max, s.step);
    const auto& info = schema.settings[i];
    const bool sync = !key.compare(0, 2, "ko");
    // Labels, each with the byte that a choice stores.
    for (unsigned j = 0; j < s.options; ++j) {
      uint16_t id = 0;
      const auto text = xp_web_option(&schema, i, j, &id);
      if (text.data)
        line(" \"%.*s\"", static_cast<int>(text.len), text.data);
      else
        line(" %s", name(id));
      if (!sync && info.valueSetter && !text.data) {
        xp_web_set_setting(&schema, i, j, {});
        const uint8_t stored = key == "shortPwrBtn"    ? SETTINGS.shortPwrBtn
                               : key == "doublePwrBtn" ? SETTINGS.doublePwrBtn
                                                       : SETTINGS.longPressMenuFunction;
        line("=%u", stored);
      }
    }
    out += '\n';
    if (sync) continue;
    // The number a stored byte shows as, also when the board has no such choice.
    uint8_t* coded = key == "shortPwrBtn"             ? &SETTINGS.shortPwrBtn
                     : key == "doublePwrBtn"          ? &SETTINGS.doublePwrBtn
                     : key == "longPressMenuFunction" ? &SETTINGS.longPressMenuFunction
                                                      : nullptr;
    if (coded) {
      out += "shown";
      for (unsigned raw = 0; raw < 14; ++raw) {
        *coded = raw;
        xp_web_setting(&schema, i, true, &s, ids);
        line(" %d", s.value);
      }
      out += '\n';
    }
    if (!deep || s.hidden) continue;
    const auto read = [&] {
      xp_web_setting(&schema, i, true, &s, ids);
      if (!s.has_value) abort();
      line(" %d", s.value);
    };
    if (key == "fontFamily") {
      out += "shown";
      for (const char* family : {"", "Alpha", "Beta Font", "beta font", "missing"})
        for (int stored : {0, 1, 255}) {
          strcpy(SETTINGS.sdFontFamilyName, family);
          SETTINGS.fontFamily = stored;
          read();
        }
      out += '\n';
    } else if (key == "fontSize") {
      out += "shown";
      for (int stored : {0, 8, 11, 12, 13, 14, 17, 22, 255}) {
        SETTINGS.fontPointSize = stored;
        read();
      }
      out += '\n';
    } else if (key == "dictionaryName") {
      out += "shown";
      for (const char* stored : {"", "de", "english", "gone"}) {
        strcpy(SETTINGS.dictionaryName, stored);
        read();
      }
      out += '\n';
    }
    // Every other byte of the record must keep its value.
    out += "set";
    const auto change = [&](int32_t value, const std::string& text) {
      prefill();
      xp_web_set_setting(&schema, i, value, view(text));
      line(" %016llx", static_cast<unsigned long long>(hash(record(), RECORD)));
    };
    if (s.kind == XP_WEB_STRING) {
      for (const char* text : {"", "/new", "/exactly/sixty-three/bytes/long/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"})
        change(0, text);
    } else if (s.kind == XP_WEB_VALUE) {
      change(s.min, "");
      change(s.max, "");
    } else {
      for (unsigned j = 0; j < (s.kind == XP_WEB_TOGGLE ? 2 : s.options); ++j) change(j, "");
    }
    out += '\n';
  }
}

static uint32_t board() {
  using namespace BoardConfig;
  const auto& p = table_test::probes;
  const bool facts[] = {hasTouch(),
                        hasHomeKey(),
                        CrossPointSettings::hasPowerDoubleClick(),
                        CrossPointSettings::fadingFixSupported(),
                        p.cover,
                        isEegoA4(),
                        FREEINK_CAP_FRONTLIGHT,
                        FREEINK_CAP_WARMLIGHT,
                        FREEINK_CAP_HAPTIC,
                        CROSSPOINT_VECTOR_FONTS,
                        FREEINK_DEVICE_PICCO,
                        hasHorizontalKeys(),
                        CrossPointSettings::defaultDoublePwrBtn() != 0,
                        p.light,
                        p.warm,
                        p.toggle,
                        p.tilt,
                        p.clock};
  uint32_t bits = 0;
  for (size_t i = 0; i < std::size(facts); ++i) bits |= uint32_t{facts[i]} << i;
  return bits;
}
static void list(bool deep) {
  store();
  screen();
  web(deep);
}

int main(int argc, char** argv) {
  using namespace BoardConfig;
  const std::string family = argv[1];
  const bool full = argc > 2;
  memset(record(), 0, RECORD);
  auto natural = [&](const char* label) {
    auto& p = table_test::probes;
    p = {hasPwmFrontlight() || hasI2cFrontlight(),
         hasColorTemperatureFrontlight(),
         FREEINK_DEVICE_PICCO,
         true,
         true,
         CROSSPOINT_VECTOR_FONTS};
    for (bool with : {false, true}) {
      files = with;
      out.clear();
      list(true);
      // Setting a row must not leak into the next listing.
      memset(record(), 0, RECORD);
      printf("= %s %05x files=%d %016llx\n", label, board(), with, (unsigned long long)hash(out.data(), out.size()));
      if (full && with && family == label) fputs(out.c_str(), stdout);
    }
  };
#if FREEINK_DEVICE_X3
  selectDevice(Board::XteinkX3);
  natural((family + "-x3").c_str());
  selectDevice(Board::XteinkX4);
#endif
  natural(family.c_str());
  // Every combination of the run-time facts, also those no board has today.
  grid = true;
  const auto original = ACTIVE;
  constexpr decltype(ACTIVE.board) boards[] = {Board::XteinkX4, Board::EegoA4, Board::OnePage};
  for (unsigned outer = 0; outer < 96; ++outer) {
    ACTIVE = original;
    ACTIVE.touch.controller = outer & 1 ? TouchController::Cst816s : TouchController::None;
    ACTIVE.touch.hasHomeKey = outer & 2;
    ACTIVE.inputStyle = outer & 4 ? InputStyle::DigitalButtons : InputStyle::DigitalConfirmPowerHold;
    files = outer & 16;
    ACTIVE.board = boards[outer / 32];
    out.clear();
    uint32_t bits = 0;
    for (unsigned inner = 0; inner < 64; ++inner) {
      table_test::probes = {bool(inner & 1),  bool(inner & 2),  (inner >> 2 & 3) != 0,
                            bool(inner & 16), bool(inner & 32), bool(outer & 8)};
      SETTINGS.slideSwitchAction = (inner >> 2 & 3) ? (inner >> 2 & 3) - 1 : 0;
      bits = board();
      list(false);
      line("switch %u bits %05x\n", SETTINGS.slideSwitchAction, bits);
    }
    printf("+ %s %05x files=%d %016llx\n", family.c_str(), bits, files,
           (unsigned long long)hash(out.data(), out.size()));
  }
}
