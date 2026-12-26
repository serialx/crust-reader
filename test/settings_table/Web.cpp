// Compares the settings page of the web server for the pinned parent and for
// the Rust table: the answer to GET /api/settings and to each POST, the bytes
// of the settings after it, and the edits of the sync rows.
#define main oracle_main
#define xp_sd_catalog_query oracle_catalog_query
#include "Oracle.cpp"
#undef xp_sd_catalog_query
#undef main

#include <xp_settings_table.h>

#include <memory>
#include <random>

static const std::vector<std::string> DICTIONARIES{"de", "english", std::string(127, 'd')};
static std::vector<std::string> foldersOnCard;
static bool refuse;
static const char* const FAMILY_NAMES[] = {"Alpha", "Beta Font", LONG_FAMILY.c_str()};

extern "C" {
void* xp_test_web_settings_new();
void xp_test_web_settings_delete(void*);
size_t xp_test_web_settings_fonts(void*, const char* const* names, size_t count, const uint32_t* sizes);
void xp_test_fail_allocation_after(size_t);
void xp_test_web_setting(void*, size_t, bool, XpWebSetting*);
XpWebText xp_test_web_option(void*, size_t, size_t);
void xp_test_web_set(void*, size_t, int32_t, XpWebText);

const char* xp_test_label(uint16_t id) { return name(id); }
uint8_t* xp_settings_record() { return record(); }
XpSettingsProbes xp_settings_board() {
  XpSettingsProbes probes{};
  const auto bits = board();
  for (unsigned i = 0; i <= XP_SETTINGS_CLOCK; ++i) probes.present[i] = (bits >> i) & 1;
  return probes;
}
void* xp_settings_folders_new(XpDictionaryRegistry* io) {
  foldersOnCard = DICTIONARIES;
  static int folders;
  *io = {nullptr,
         [](void*, uint8_t, const uint8_t*) { return false; },
         [](void*, uint8_t, uint8_t*) { return uint8_t{0}; },
         [](void*, uint8_t) {},
         [](void*, const uint8_t*) { return false; },
         [](void*, const uint8_t*, size_t, const uint8_t*, size_t) {},
         [](void*, uint8_t, const uint8_t*) {}};
  return &folders;
}
size_t xp_settings_folders_count(const void*) { return files ? DICTIONARIES.size() : 0; }
void xp_settings_folders_swap(void*, size_t i, size_t j) { foldersOnCard[i].swap(foldersOnCard[j]); }
const char* xp_settings_folder(const void*, size_t i) { return foldersOnCard[i].c_str(); }
void xp_settings_folders_delete(void*) {}
}

struct Page {
  bool rust;
  WebSchema schema;
  void* rows = nullptr;
  std::string trace, keys, post;
  bool hasKeys = false, hasPost = false;

  uint32_t sizes[8]{};

  explicit Page(bool rust) : rust(rust) {
    for (int size : files ? std::vector<int>{8, 10, 12, 15, 100, 255} : std::vector<int>{12, 14, 16, 18})
      sizes[size / 32] |= 1u << size % 32;
    if (rust) {
      rows = xp_test_web_settings_new();
      return;
    }
    XpSdName names[3]{};
    for (int i = 0; i < 3; ++i) {
      names[i].text.heap = FAMILY_NAMES[i];
      names[i].length = strlen(FAMILY_NAMES[i]);
      names[i].capacity = 64;
    }
    XpSdChoices choices{};
    choices.names = names;
    choices.stride = sizeof(names[0]);
    choices.count = files ? 3 : 0;
    memcpy(choices.sizes, sizes, sizeof(sizes));
    std::vector<DictionaryEntry> dictionaries;
    if (files) {
      auto sorted = DICTIONARIES;
      std::sort(sorted.begin(), sorted.end());
      for (const auto& folder : sorted) dictionaries.push_back({folder, ""});
    }
    forEachSetting<false>(
        "STR_NOTO_SANS", "STR_NONE_OPT", nullptr, &dictionaries, [](const char*) { return true; },
        [&](SettingInfo& s) { schema.settings.push_back(std::move(s)); }, &choices);
  }
  ~Page() {
    if (rust) xp_test_web_settings_delete(rows);
  }
  Page(const Page&) = delete;

  size_t count() {
    if (!rust) return schema.settings.size();
    xp_test_fail_allocation_after(refuse ? 0 : SIZE_MAX);
    const size_t rowCount = xp_test_web_settings_fonts(rows, FAMILY_NAMES, files ? 3 : 0, sizes);
    xp_test_fail_allocation_after(SIZE_MAX);
    return rowCount;
  }
  void setting(size_t i, bool read, XpWebSetting* out) {
    if (rust) {
      xp_test_web_setting(rows, i, read, out);
    } else {
      uint16_t ids[2];
      xp_web_setting(&schema, i, read, out, ids);
      out->name = view(name(ids[0]));
      if (static_cast<StrId>(ids[1]) != StrId::STR_NONE_OPT) out->category = view(name(ids[1]));
    }
    // web/server/settings.rs reads the sync rows from their own store.
    if (read && sync(out->key)) {
      if (out->kind == XP_WEB_STRING)
        out->text = view("synthetic");
      else
        out->value = 1;
      out->has_value = true;
    }
  }
  static bool sync(XpWebText key) { return key.len > 2 && !memcmp(key.data, "ko", 2); }
  void set(size_t i, int32_t value, XpWebText text) {
    XpWebSetting s;
    setting(i, false, &s);
    if (sync(s.key))
      trace += "[sync " + copy(s.key) + " " + std::to_string(value) + " " + copy(text) + "]";
    else if (rust)
      xp_test_web_set(rows, i, value, text);
    else
      xp_web_set_setting(&schema, i, value, text);
  }
};

static Page& page(void* p) { return *static_cast<Page*>(p); }
static void add(void* p, XpWebText text) { page(p).trace += copy(text); }

static std::string request(bool rust, const char* post, const char* keys) {
  Page p(rust);
  if (post) p.post = post, p.hasPost = true;
  if (keys) p.keys = keys, p.hasKeys = true;
  XpWebServices services{};
  services.argument = [](void* p, const char* key) -> XpWebText {
    auto& at = page(p);
    if (key && !strcmp(key, "plain") && at.hasPost) return view(at.post);
    if (key && !strcmp(key, "keys") && at.hasKeys) return view(at.keys);
    return {};
  };
  services.send = [](void* p, uint16_t code, const char* type, XpWebText body) {
    page(p).trace += "<" + std::to_string(code) + " " + type + ">";
    add(p, body);
  };
  services.header = [](void* p, const char* key, XpWebText value) { page(p).trace += key, add(p, value); };
  services.chunk = [](void* p, XpWebText text) { add(p, text); };
  services.length = [](void* p, size_t n) { page(p).trace += "<length " + std::to_string(n) + ">"; };
  services.watchdog = services.yield = [](void*) {};
  services.flags = [](void*) { return 0u; };
  XpWebConfig config{};
  config.files = &services;
  config.count = [](void* p, uint32_t, XpWebFontChoicesStage stage, XpSdChoices*) {
    return stage == XP_WEB_FONT_CHOICES_COPY ? page(p).count() : 0;
  };
  config.setting = [](void* p, size_t i, bool read, XpWebSetting* out) { page(p).setting(i, read, out); };
  config.option = [](void* p, size_t i, size_t j) {
    auto& at = page(p);
    if (at.rust) return xp_test_web_option(at.rows, i, j);
    uint16_t id = 0;
    const auto text = xp_web_option(&at.schema, i, j, &id);
    return text.data ? text : view(name(id));
  };
  config.set_setting = [](void* p, size_t i, int32_t value, XpWebText text) { page(p).set(i, value, text); };
  config.save_settings = [](void* p) { page(p).trace += "[save]"; };
  config.diagnostic = [](void* p, uint32_t event, size_t n, XpWebText text) {
    page(p).trace += "[event " + std::to_string(event) + " " + std::to_string(n) + " ";
    add(p, text);
    page(p).trace += "]";
  };
  xp_web_config(&p, &config, post ? XP_WEB_SETTINGS_POST : XP_WEB_SETTINGS_GET);
  return p.trace;
}

static size_t requests, changes;
static std::string last;
static void both(const char* post, const char* keys = nullptr) {
  uint8_t before[RECORD], parent[RECORD];
  memcpy(before, record(), RECORD);
  const auto expected = request(false, post, keys);
  memcpy(parent, record(), RECORD);
  memcpy(record(), before, RECORD);
  last = request(true, post, keys);
  ++requests;
  changes += memcmp(before, parent, RECORD) != 0;
  if (last == expected && !memcmp(record(), parent, RECORD)) return;
  size_t at = 0;
  while (at < last.size() && at < expected.size() && last[at] == expected[at]) ++at;
  at = at > 60 ? at - 60 : 0;
  size_t byte = 0;
  while (byte < RECORD && record()[byte] == parent[byte]) ++byte;
  printf(
      "board %05x files=%d post=%.200s keys=%s first different byte of the settings %zu\n  parent ...%.200s\n  rust   "
      "...%.200s\n",
      board(), files, post ? post : "-", keys ? keys : "-", byte, expected.c_str() + at, last.c_str() + at);
  exit(1);
}

static std::mt19937 generator(1);
static void scramble() {
  for (size_t i = 0; i < RECORD; ++i) record()[i] = generator() % (generator() % 2 ? 16 : 256);
  auto& s = SETTINGS;
  const auto put = [](char* field, size_t size, const std::vector<std::string>& texts) {
    const auto& text = texts[generator() % texts.size()];
    strncpy(field, text.c_str(), size - 1);
    field[size - 1] = 0;
  };
  put(s.sdFontFamilyName, sizeof(s.sdFontFamilyName), {"", "Alpha", "beta font", LONG_FAMILY, "gone"});
  put(s.dictionaryName, sizeof(s.dictionaryName), {"", "de", "english", std::string(127, 'd'), std::string(126, 'd')});
  put(s.opdsDownloadFolder, sizeof(s.opdsDownloadFolder),
      {"", "/books", "/\"quoted\"\\\n\xc3\xa9", std::string(63, 'p')});
}

static void gets() {
  for (int i = 0; i < 6; ++i) {
    scramble();
    both(nullptr);
  }
  for (const char* keys :
       {"", "fontSize", "fontFamily,uiTheme", ",,", "shortPwrBtn,missing,sleepScreen", "koUsername", "Fontsize"})
    both(nullptr, keys);
}

static void posts() {
  std::vector<std::string> bodies{"", " ", "{", "[]", "{}", "7", "{\"missing\":1}", std::string(40, '[')};
  std::string all[4] = {"{", "{", "{", "{"};
  Page parent(false);
  for (size_t i = 0; i < parent.count(); ++i) {
    XpWebSetting s;
    parent.setting(i, false, &s);
    // Rows that the page hides must stay refused.
    const std::string key = "\"" + copy(s.key) + "\":";
    const auto body = [&](const std::string& value) { bodies.push_back("{" + key + value + "}"); };
    for (const char* value : {"-1", "0", "1", "2", "255", "256", "2147483648", "1.9", "true", "false", "null", "\"\"",
                              "\"1\"", "\"text\"", "\"a\\u0000b\"", "[1]", "{\"a\":1}"})
      body(value);
    const int top = s.kind == XP_WEB_VALUE ? s.max : static_cast<int>(s.options);
    for (int value = s.min - 1; value <= top + 1; ++value) body(std::to_string(value));
    if (s.string_capacity)
      for (size_t n : {s.string_capacity - 2, s.string_capacity - 1, s.string_capacity})
        body("\"" + std::string(n, 'x') + "\"");
    for (int j = 0; j < 4; ++j) {
      const int value = s.kind == XP_WEB_VALUE ? s.min + j * (s.max - s.min) / 3 : top ? j * (top - 1) / 3 : j % 2;
      all[j] += (i ? "," : "") + key + (s.kind == XP_WEB_STRING ? "\"new\"" : std::to_string(value));
    }
  }
  for (auto& body : all) bodies.push_back(body + "}");
  both(nullptr);
  for (const auto& body : bodies) {
    scramble();
    both(body.c_str());
  }
}

// Memory is refused for the font names. The parent restarted the device here.
// Both routes must answer with the error, and must not change, save or log.
static void refused() {
  files = refuse = true;
  bool failed = false;
  scramble();
  uint8_t before[RECORD];
  memcpy(before, record(), RECORD);
  for (const char* post : {static_cast<const char*>(nullptr), "{\"sleepTimeoutMinutes\":7,\"koUsername\":\"new\"}"}) {
    const auto answer = request(true, post, nullptr);
    if (answer == "<503 text/plain>Out of memory" && !memcmp(before, record(), RECORD)) continue;
    printf("board %05x %s without memory for the font names: %.200s\n", board(), post ? "POST" : "GET", answer.c_str());
    failed = true;
  }
  if (failed) exit(1);
  refuse = false;
}

int main(int, char** argv) {
  using namespace BoardConfig;
  // The two sync rows with a password must never answer with their text.
  const auto natural = [] {
    table_test::probes = {hasPwmFrontlight() || hasI2cFrontlight(),
                          hasColorTemperatureFrontlight(),
                          FREEINK_DEVICE_PICCO,
                          true,
                          true,
                          CROSSPOINT_VECTOR_FONTS};
    for (bool with : {false, true}) {
      files = with;
      gets();
      if (last.empty()) abort();
      posts();
    }
  };
#if FREEINK_DEVICE_X3
  selectDevice(Board::XteinkX3);
  natural();
  selectDevice(Board::XteinkX4);
#endif
  natural();
  refused();
  if (!requests || !changes) abort();
  printf("%s: %zu requests, %zu of them change a setting\n", argv[1], requests, changes);
}
