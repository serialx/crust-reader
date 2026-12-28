// Same inputs as the parent comparison. Emit a length-prefixed trace and
// every byte of the resulting settings store after each request.
#include <xp_settings_table.h>

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <memory>
#include <random>

#include "SettingsBoard.inc"
#include "xp_web.h"

static const char* const NAMES[] = {
#include "names.inc"
};
static constexpr size_t RECORD = 704;
static const std::string LONG_FAMILY(40, 'f');
static bool files;
static uint8_t* record() { return xp_settings_record(); }
static XpWebText view(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
static XpWebText view(const char* s) { return {reinterpret_cast<const uint8_t*>(s), s ? strlen(s) : 0}; }
static std::string copy(XpWebText s) { return {reinterpret_cast<const char*>(s.data), s.len}; }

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

const char* xp_test_label(uint16_t id) { return NAMES[id]; }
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
  void* rows = nullptr;
  std::string trace, keys, post;
  bool hasKeys = false, hasPost = false;

  uint32_t sizes[8]{};

  Page() {
    for (int size : files ? std::vector<int>{8, 10, 12, 15, 100, 255} : std::vector<int>{12, 14, 16, 18})
      sizes[size / 32] |= 1u << size % 32;
    rows = xp_test_web_settings_new();
  }
  ~Page() { xp_test_web_settings_delete(rows); }
  Page(const Page&) = delete;

  size_t count() {
    xp_test_fail_allocation_after(refuse ? 0 : SIZE_MAX);
    const size_t rowCount = xp_test_web_settings_fonts(rows, FAMILY_NAMES, files ? 3 : 0, sizes);
    xp_test_fail_allocation_after(SIZE_MAX);
    return rowCount;
  }
  void setting(size_t i, bool read, XpWebSetting* out) {
    xp_test_web_setting(rows, i, read, out);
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
    else
      xp_test_web_set(rows, i, value, text);
  }
};

static Page& page(void* p) { return *static_cast<Page*>(p); }
static void add(void* p, XpWebText text) { page(p).trace += copy(text); }

static std::string request(const char* post, const char* keys) {
  Page p;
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
    return xp_test_web_option(at.rows, i, j);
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
static void replay(const char* post, const char* keys = nullptr) {
  uint8_t before[RECORD];
  memcpy(before, record(), RECORD);
  last = request(post, keys);
  ++requests;
  changes += memcmp(before, record(), RECORD) != 0;
  printf("%zu:", last.size());
  fwrite(last.data(), 1, last.size(), stdout);
  fwrite(record(), 1, RECORD, stdout);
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
    replay(nullptr);
  }
  for (const char* keys :
       {"", "fontSize", "fontFamily,uiTheme", ",,", "shortPwrBtn,missing,sleepScreen", "koUsername", "Fontsize"})
    replay(nullptr, keys);
}

static void posts() {
  std::vector<std::string> bodies{"", " ", "{", "[]", "{}", "7", "{\"missing\":1}", std::string(40, '[')};
  std::string all[4] = {"{", "{", "{", "{"};
  // Include negative probes for named hidden keys. Live descriptors deliberately
  // omit those names, so derive the requests from the recorded input bounds.
  size_t count;
  if (!(std::cin >> count)) abort();
  for (size_t i = 0; i < count; ++i) {
    std::string name;
    int kind, minimum, top;
    size_t capacity;
    if (!(std::cin >> name >> kind >> minimum >> top >> capacity)) abort();
    const std::string key = "\"" + name + "\":";
    const auto body = [&](const std::string& value) { bodies.push_back("{" + key + value + "}"); };
    for (const char* value : {"-1", "0", "1", "2", "255", "256", "2147483648", "1.9", "true", "false", "null", "\"\"",
                              "\"1\"", "\"text\"", "\"a\\u0000b\"", "[1]", "{\"a\":1}"})
      body(value);
    for (int value = minimum - 1; value <= top + 1; ++value) body(std::to_string(value));
    if (capacity)
      for (size_t n : {capacity - 2, capacity - 1, capacity}) body("\"" + std::string(n, 'x') + "\"");
    for (int j = 0; j < 4; ++j) {
      const int value = kind == XP_WEB_VALUE ? minimum + j * (top - minimum) / 3 : top ? j * (top - 1) / 3 : j % 2;
      all[j] += (i ? "," : "") + key + (kind == XP_WEB_STRING ? "\"new\"" : std::to_string(value));
    }
  }
  for (auto& body : all) bodies.push_back(body + "}");
  replay(nullptr);
  for (const auto& body : bodies) {
    scramble();
    replay(body.c_str());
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
    const auto answer = request(post, nullptr);
    if (answer == "<503 text/plain>Out of memory" && !memcmp(before, record(), RECORD)) continue;
    fprintf(stderr, "%s without memory for the font names: %.200s\n", post ? "POST" : "GET", answer.c_str());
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
