#include <xp_epub_session.h>
#include <xp_ui_dictionary.h>

#include <cmath>
#include <cstdio>
#include <memory>
#ifdef XP_FROZEN_DICTIONARY
#define XpDictionaryFile FrozenFile
#define XpDictionaryZip FrozenZip
#define XpDictionaryOpen FrozenOpen
#define XpDictionaryIndex FrozenIndex
#define XpDictionaryDefinition FrozenDefinition
#define XpDictionaryLookup FrozenLookup
#define XpDictionaryAppend FrozenAppend
#define xp_dictionary_open frozen_open
#define xp_dictionary_index frozen_index
#define xp_dictionary_lookup frozen_lookup
#define xp_dictionary_definition frozen_definition
#define xp_dictionary_append frozen_append
extern "C" {
#include "request.inc"
}
#endif

// clang-format off
#include "Dictionary.cpp"
#ifndef XP_FROZEN_DICTIONARY
#include "../../dictionary_engine/Direct.inc"
#endif
#include "DictionaryRegistry.cpp"
#ifdef XP_FROZEN_DICTIONARY
// The frozen lookup needs openInput only. Exclude the unused host
// convenience methods, which expect the current archive's file ABI.
#define ARDUINO
#include "DictZip.cpp"
#undef ARDUINO
#else
#include "DictZip.cpp"
#endif
#include "DefinitionPayload.h"
#include <VocabularyStore.h>
// clang-format on

struct GfxRenderer {
  int angle;
  int getScreenWidth() const { return angle % 2 ? 800 : 480; }
  int getScreenHeight() const { return angle % 2 ? 480 : 800; }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) const {
    *t = 2 + angle;
    *r = 8 + angle;
    *b = 6 - angle;
    *l = 9 - angle;
  }
  int getOrientation() const { return angle; }
  int getLineHeight(int) const { return 19; }
  int textProvider() const { return 1; }
};
struct UITheme {
  int topPadding = 5, headerHeight = 24, verticalSpacing = 7, contentSidePadding = 15, buttonHintsHeight = 38,
      sideButtonHintsWidth = 18;
  int popupMarginX = 11, popupMarginY = 9, popupFrameThickness = 2, popupCornerRadius = 4,
      popupTextBaselineOffsetY = -3;
  float popupTopOffsetRatio = .4f;
  bool popupTextBold = true, popupTextInverted = false;
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  auto& getMetrics() { return *this; }
};
constexpr int UI_12_FONT_ID = 12;
int xp_native_width(const int*, int, const uint8_t*, size_t n, uint8_t, int) { return n * 9; }
struct {
  const char* dictionaryName = "Demo";
  int vocabularyHistoryEnabled = 1;
} SETTINGS;
void vTaskDelay(int) { checkpoint(); }
extern "C" int64_t xp_notes_id(char* id) {
  memset(id, 'a', 32);
  id[32] = 0;
  return 1700000000;
}
#include "HeaderBackTapTarget.h"
GfxRenderer* target;
#include "PageStorage.h"
#include "native.inc"

template <class T>
void record(const char* label, const T& value) {
  dump(label, {reinterpret_cast<const char*>(&value), sizeof(value)});
}
static void be(string& out, uint32_t n) {
  for (int i = 3; i >= 0; --i) out += char(n >> (8 * i));
}
static void le(string& out, uint32_t n, int bytes) {
  for (int i = 0; i < bytes; ++i) out += char(n >> (8 * i));
}
static const string base = "/dictionaries/Demo/test";
static void entry(string word, uint32_t pos, uint32_t len) {
  auto& out = card[base + ".idx"];
  out += word;
  out += '\0';
  be(out, pos);
  be(out, len);
}
static void alias(string word, uint32_t n) {
  auto& out = card[base + ".syn"];
  out += word;
  out += '\0';
  be(out, n);
}
static void folder(const string& root, const string& name, const string& stem) {
  card[root] = "<DIR>";
  card[root + "/" + name] = "<DIR>";
  auto path = root + "/" + name + "/" + stem;
  card[path + ".idx"] = "";
  card[path + ".dict"] = "";
}
#include "Rows.h"

static void registry() {
  for (string root : {"/dictionaries", "/.dictionaries"}) {
    for (int i = 0; i < 20; ++i) {
      string name = "aaaaa";
      for (int bit = 0; bit < 5; ++bit)
        if (i & (1 << bit)) name[bit] = 'A';
      folder(root, name, root == "/dictionaries" ? "main" : "hidden");
    }
    folder(root, "duplicate", "one");
  }
  for (int n : {127, 128}) folder("/dictionaries", string(n, char('a' + n % 2)), "stem");
  folder("/dictionaries", "\xc3\x89lan", "z");
  folder("/dictionaries", "\xff", "z");
  folder("/dictionaries", "ambiguous", "a");
  folder("/dictionaries", "ambiguous", "b");
  folder("/dictionaries", "missing", "z");
  card.erase("/dictionaries/missing/z.dict");
  std::vector<DictionaryEntry> list;
  DictionaryRegistry::discover(list);
  if (!failAt) assert(list.size() > 32);
  if (fault == "order" && list.size() > 1) std::swap(list.front(), list.back());
  printf("list %zu %zu\n", list.size(), list.capacity());
  for (const auto& x : list) {
    dump("name", x.name);
    dump("stem", x.stem);
  }
  memset(settingsBytes, 0, sizeof(settingsBytes));
  settingsRows(0);
  for (const char* target : {"duplicate", "ambiguous", "missing", "none", "\xff"}) {
    DictionaryRegistry::Context c;
    string path;
    c.resolved = &path;
    auto io = DictionaryRegistry::services(c);
    bool ok = xp_dictionary_registry(&io, reinterpret_cast<const uint8_t*>(target), strlen(target), false);
    printf("resolve %d\n", ok);
    dump("path", path);
  }
}
static void fixture(bool html = false) {
  folder("/dictionaries", "Demo", "test");
  card[base + ".ifo"] = html ? "sametypesequence=h\n" : "sametypesequence=m\n";
  card[base + ".dict"] = "firstlastboxdoglovemakerunstopstory";
  entry("apple", 0, 5);
  entry("apple", 5, 4);
  entry("box", 9, 3);
  entry("dog", 12, 3);
  entry("love", 15, 4);
  entry("make", 19, 4);
  entry("run", 23, 3);
  entry("stop", 26, 4);
  entry("story", 30, 5);
  for (int i : {0, 1, 0, 8}) alias("alias", i);
  alias("broken", 999);
}
static void compressed(int corrupt) {
  card.erase(base + ".dict");
  card.erase(base + ".syn");
  card[base + ".idx"].clear();
  entry("cross", 510, 520);
  string data("\x1f\x8b\x08\x04", 4);
  data.append(6, '\0');
  le(data, 16, 2);
  data += "RA";
  for (int n : {12, 1, 512, 3, 517, 517, 517}) le(data, n, 2);
  for (int i = 0; i < 3; i++) {
    data += char(i == corrupt ? 7 : 1);
    le(data, 512, 2);
    le(data, 65535 - 512, 2);
    data.append(512, char('a' + i));
  }
  le(data, 0, 4);
  le(data, 1536, 4);
  card[base + ".dict.dz"] = data;
}
static bool prepare(Dictionary& d) {
  bool ok = d.open("Demo");
  printf("open result %d %d %d\n", ok, d.isOpen(), d.definitionsAreHtml());
  if (!ok) return false;
  printf("needs %d\n", d.needsIndex());
  Dictionary::IndexResult result{};
  ok = d.buildIndex([](void*) { checkpoint(); }, nullptr, &result);
  printf("index %d %d\n", ok, int(result));
  return ok;
}
static void search(Dictionary& d, const char* word) {
  DictionaryBuffer out;
  string title = "old";
  Dictionary::LookupResult result{};
  bool ok = d.lookup(word, out, title, &result);
  printf("find %s %d %d %zu\n", word, ok, int(result), out.capacity());
  if (fault == "truncate" && !title.empty()) title.pop_back();
  dump("title", title);
  dump("body", out.view());
  if (out.size()) assert(!out.data()[out.size()]);
}
// Reuse the same output after success and after a read or decode refusal.
// Append keeps the prefix. Replace discards it once the read can begin.
static void reuse(bool zip) {
  fixture();
  if (zip) {
    compressed(-1);
    card["/.crosspoint/dict.tmp"] = string(3000, 'x');
  } else {
    card[base + ".ifo"].clear();
    card[base + ".dict"] = string("m<&>\0hno end", 12);
  }
  Dictionary d;
  if (!d.open("Demo")) return;
  DictionaryBuffer out;
  if (!out.reserve(6)) return;
  out.append("prior", 5);
  for (bool append : {true, false, true}) {
    Dictionary::LookupResult status = Dictionary::LookupResult::Decompress;
    bool capped = false;
    DictLocation loc = zip ? DictLocation{510, 520, true} : DictLocation{0, 5, true};
    bool ok = d.readDefinition(loc, out, &status, append && fault != "replace", &capped);
    printf("reuse %d %u %d %zu %zu\n", ok, unsigned(status), capped, out.size(), out.capacity());
    dump("output", out.view());
    if (!zip) {
      ok = d.readDefinition({5, 7, true}, out, &status, true, &capped);
      printf("malformed %d %u %d\n", ok, unsigned(status), capped);
      dump("after", out.view());
    }
  }
}
static void rebuild() {
  fixture();
  Dictionary d;
  assert(prepare(d));
  for (const char* suffix : {".idx", ".syn"}) {
    alias("late", 1);
    if (string_view(suffix) == ".idx") entry("z", 0, 1);
    assert(d.needsIndex());
    assert(d.buildIndex());
    assert(!d.needsIndex());
    for (string sidecar : {".qidx", ".sidx"}) {
      auto& file = card[base + sidecar];
      if (fault == "size") file.at(16) ^= 1;
      dump("rebuilt", file);
      if (fault == "size") file.at(16) ^= 1;
    }
  }
}
static void reopen() {
  fixture();
  Dictionary d;
  if (!d.open("Demo")) return;
  bool ok = d.open("Demo");
  printf("second %d %d %d\n", ok, d.isOpen(), d.needsIndex());
  if (ok) search(d, "apple");
}
static void language() {
  for (string tag : {"en-US", "und", "", "zz-ZZ", "de"}) {
    auto lang = xp_hyphen_language(reinterpret_cast<const uint8_t*>(tag.data()), tag.size());
    for (int fallback : {0, 1}) {
      XpBreak breaks[32]{};
      size_t needed = 0;
      auto ok =
          xp_hyphen_breaks(lang, reinterpret_cast<const uint8_t*>("dictionary"), 10, fallback, breaks, 32, &needed);
      printf("lang %s %d %d %d %zu\n", tag.c_str(), lang, fallback, ok, needed);
      for (size_t i = 0; i < needed; ++i) record("break", breaks[i]);
    }
  }
}
static void layout() {
  for (int angle = 0; angle < 4; angle++) {
    GfxRenderer r{angle};
    target = &r;
    HeaderBackTapTarget::set(3, 8, 29, 17);
    for (int x : {-1, 2, 3, 31, 32})
      for (int y : {-1, 7, 8, 24, 25}) {
        XpUiDefinitionLayout layout{};
        printf("header %d %d %d\n", x, y, child_definition_layout(&layout, x, y));
        record("inline", layout);
      }
    HeaderBackTapTarget::clear();
    XpUiDefinitionLayout layout{};
    printf("cleared %d\n", child_definition_layout(&layout, 3, 8));
    XpUiDictionaryPopup p{};
    child_dictionary_popup_layout(&p);
    record("popup", p);
    for (int n : {0, 1, 16}) {
      XpUiCommand commands[16]{};
      XpUiScene scene{};
      bool ok = dictionaryUiPopup(r, "Definition", commands, n, scene);
      printf("popup %d %d %u %u\n", n, ok, scene.command_count, scene.refresh);
      for (unsigned i = 0; i < scene.command_count; i++) record("draw", commands[i]);
    }
  }
}
// The displayed slot survives a failed nested lookup or Back. The candidate
// stays private until the production commit leaf moves all its Pages.
static void pageHistory(size_t count) {
  XpDefinitionPayloadStorage bytes{};
  auto& payload = *::new (&bytes) DefinitionPayload{};
  auto& shown = payload.slots[0].pages;
  auto& next = payload.slots[1].pages;
  if (batch(shown, 100, 2)) {
    for (uint32_t first : {200, 300}) {
      puts(first == 200 ? "nested" : "Back");
      const auto* previous = shown[0].get();
      const auto earlier = previous->visibleTextOffset;
      const auto previousCount = shown.size();
      if (!batch(next, first, first == 200 ? count : 2)) {
        assert(next.empty() && shown.size() == previousCount && shown[0].get() == previous);
        for (size_t i = 0; i < previousCount; ++i) {
          assert(shown[i] && shown[i]->visibleTextOffset == earlier + i);
        }
        printf("kept %u %zu\n", earlier, shown.size());
        break;
      }
      assert(first != 200 || count <= 64);
      const auto* candidate = next[0].get();
      printf("commit %u\n", first);
      commit(&bytes);
      assert(next.empty() && shown[0].get() == candidate);
      printf("shown %u %zu\n", shown[0]->visibleTextOffset, shown.size());
    }
    if (batch(payload.selectionPages, 400, 1) && fault == "swap-drops") {
      std::swap(payload.selectionPages, shown);
    }
  }
  puts("drop payload");
  std::destroy_at(&payload);
}

static void pageLimits() {
  HtmlPages rows;
  assert(batch(rows, 10, 1) == 1);
  assert(batch(rows, 20, 0) == 0);
  assert(batch(rows, 30, 64) == 64);
  assert(batch(rows, 100, 65) == 0);
}

static void pages() {
  HtmlPages pages;
  XpPageInfo info{};
  info.arena_size = 17;
  assert(pages.reserve(64));
  for (unsigned i = 0; i <= 64; i++) {
    auto p = pages.append(info, i);
    printf("page %u %d %zu\n", i, p != nullptr, pages.size());
    assert(bool(p) == (i != 64));
    if (p) memset(p, i, 17);
  }
  const auto before = Page::releases;
  if (fault == "clear") pages.clear();
  puts("clear");
  pages.clear();
  assert(Page::releases == before + 64);
  pages.clear();
  assert(pages.empty());
  auto saved = countOps;
  failAt = saved + 1;
  assert(!pages.reserve(65));
  assert(pages.empty());
  failAt = 0;
  assert(pages.reserve(64));
}

XpAppText span(string_view s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
static void transfer() {
  fixture();
  using namespace readerLookup;
  XpEpubLookupStorage owner{};
  XpDefinitionPayloadStorage bytes{};
  init(&owner, span("alias"));
  auto run = [&] {
#ifdef XP_FROZEN_DICTIONARY
    auto o = open(&owner);
    if (!xp_dictionary_open(&o)) return;
    auto i = index(&owner);
    if (xp_dictionary_index(&i, true)) return;
    auto f = find(&owner);
    if (xp_dictionary_lookup(&f)) return;
#else
    void* dictionary;
    auto folder = xp_reader_folder(&owner, &dictionary);
    if (!xp_dictionary_open(dictionary, folder)) return;
    if (xp_dictionary_index(xp_reader_index(&owner), true, xp_reader_yield, nullptr)) return;
    auto query = xp_reader_query(&owner);
    if (xp_dictionary_lookup(&query)) return;
#endif
    auto& live = get(&owner);
    auto* buffer = live.definition.data();
    auto save = [&] { xp_vocabulary_append(&owner, span("Book"), span("Author"), span("Chapter"), 9, 7, 41, nullptr); };
    puts("vocabulary");
    save();
    if (fault == "extra") save();
    uint8_t html = 0;
    auto sink = [](void*, XpAppText title) -> uint8_t {
      dump("query", {reinterpret_cast<const char*>(title.data), title.len});
      return !fail("title");
    };
    if (!payloadLookup(&bytes, &owner, sink, nullptr, &html)) return;
    auto& payload = DefinitionPayload::get(&bytes);
    auto& current = payload.slots[0];
    assert(current.textView().data() == buffer);
    printf("moved %d %zu %zu\n", html, live.definition.size(), live.query.size());
    discard(&owner);
    discard(&owner);
    auto show = [&] {
      auto head = child_definition_headword(&bytes);
      dump("head", {reinterpret_cast<const char*>(head.data), head.len});
      dump("definition", current.textView());
    };
    show();
    for (const char* word : {"dog", "missing", "alias"}) {
      if (string_view(word) == "alias") puts("Back");
      printf("navigate %s\n", word);
#ifdef XP_FROZEN_DICTIONARY
      auto request = payloadFind(&bytes, 1, &owner, span(word));
#else
      auto request = xp_reader_payload(&bytes, 1, &owner, span(word));
#endif
      auto status = xp_dictionary_lookup(&request);
      printf("candidate %u\n", status);
      if (status) {
        payload.slots[1].releasePayload();
        show();
        continue;
      }
      DefinitionRelease::watched = current.textView().data();
      commit(&bytes);
      assert(!DefinitionRelease::watched);
      show();
    }
    for (size_t block : {sizeof(DefinitionPayload::Line) * 8 - 1, sizeof(DefinitionPayload::Line) * 8}) {
      heapMax = block;
      DefinitionPayload::Slot temporary;
      printf("lines %zu %d\n", block, DefinitionPayload::reserveLines(temporary, 8));
    }
    DefinitionRelease::watched = current.textView().data();
    std::destroy_at(&payload);
    assert(!DefinitionRelease::watched);
  };
  run();
  discard(&owner);
  discard(&owner);
  drop(&owner);
}
#include <fstream>
#include <iterator>
// Observe allocations reached through Rust as well as the C++ fallible factories.
static std::map<void*, int> loans;
static int nextLoan;
static void* loan(void* p) {
  if (p) {
    assert(!loans.contains(p));
    loans[p] = ++nextLoan;
    printf("loan %d\n", nextLoan);
  }
  return p;
}
extern "C" void* heap_caps_malloc(size_t n, uint32_t) { return fail("rust alloc", n) ? nullptr : loan(malloc(n)); }
extern "C" void* heap_caps_aligned_alloc(size_t align, size_t n, uint32_t) {
  void* p = nullptr;
  if (fail("rust aligned", n) || posix_memalign(&p, align, n)) return nullptr;
  return loan(p);
}
extern "C" void heap_caps_free(void* p) {
  if (p) {
    printf("free %d\n", loans.at(p));
    loans.erase(p);
    free(p);
  }
}
extern "C" void* heap_caps_realloc(void* p, size_t n, uint32_t) {
  if (fail("rust grow", n)) return nullptr;
  int id = p ? loans.at(p) : 0;
  if (p) loans.erase(p);
  auto* q = realloc(p, n);
  if (!q && p) loans[p] = id;
  printf("grow %d\n", id);
  return loan(q);
}
static void publicDictionary() {
  folder("/.dictionaries", "Demo", "test");
  for (string suffix : {".ifo", ".idx", ".dict"}) {
    std::ifstream input("assets/Oracle/Oracle" + suffix, std::ios::binary);
    assert(input);
    card["/.dictionaries/Demo/test" + suffix] = string(std::istreambuf_iterator<char>(input), {});
  }
  Dictionary d;
  assert(prepare(d));
  search(d, "dictionary");
  search(d, "reader");
}
static void normalize() {
  auto file = Storage.open("/.crosspoint/dicthtml.tmp", O_CREAT | O_TRUNC | O_WRITE);
  if (file) printf("normalized %d\n", writeNormalizedXhtml("<h2>Title</h2>A &amp; B<br/>second", file));
}

template <class F>
void trial(const char* name, F run, bool sweep = false) {
  int total = 0;
  for (int pos = 0; pos <= total; pos++) {
    printf("case %s %d\n", name, pos);
    nextLoan = 0;
    failAt = pos;
    serial = countOps = yields = 0;
    card.clear();
    heapFree = heapMax = 1000000;
    run();
    assert(handles.empty() && loans.empty());
    if (sweep && !pos) total = countOps;
    if (pos) assert(countOps >= pos);
    for (auto& [path, value] : card) {
      if (path.ends_with(".qidx") || path.ends_with(".sidx") || path.ends_with(".tmp") || path.ends_with(".jsonl")) {
        dump("left", path);
        dump("bytes", value);
      }
    }
    printf("done %d\n", countOps);
  }
}
int main(int argc, char** argv) {
  if (argc > 1) fault = argv[1];
  trial("public", publicDictionary);
  trial("normalize", normalize, true);
  trial("registry", registry);
  for (int n : {8, 9, 15, 16, 17, 33}) trial(("ties " + std::to_string(n)).c_str(), [n] { ties(n); });
  trial("delete and rename", changes);
  trial(
      "settings partial",
      [] {
        memset(settingsBytes, 0, sizeof(settingsBytes));
        folder("/dictionaries", "first", "one");
        folder("/.dictionaries", "second", "two");
        settingsRows(0);
      },
      true);
  trial(
      "registry failure",
      [] {
        folder("/dictionaries", "A", "a");
        folder("/.dictionaries", "A", "b");
        std::vector<DictionaryEntry> v;
        DictionaryRegistry::discover(v);
        for (auto& x : v) {
          dump("name", x.name);
          dump("stem", x.stem);
        }
      },
      true);
  trial("yield", [] {
    fixture();
    card[base + ".idx"].clear();
    card[base + ".syn"].clear();
    for (int i = 0; i < 1024; ++i) {
      string word = std::to_string(1000 + i) + string(70, 'x');
      entry(word, i % 20, 1);
      alias(word, i);
    }
    Dictionary d;
    assert(prepare(d));
    assert(yields == 2);
  });
  trial(
      "lookup",
      [] {
        fixture();
        Dictionary d;
        if (prepare(d)) search(d, "alias");
      },
      true);
  trial(
      "compressed",
      [] {
        fixture();
        compressed(-1);
        Dictionary d;
        if (prepare(d)) search(d, "cross");
      },
      true);
  for (int chunk : {0, 1, 2})
    trial("corrupt", [chunk] {
      fixture();
      compressed(chunk);
      Dictionary d;
      if (prepare(d)) {
        search(d, "cross");
        compressed(-1);
        search(d, "cross");
      }
    });
  for (bool html : {false, true})
    trial("labels", [html] {
      fixture(html);
      Dictionary d;
      if (!prepare(d)) return;
      for (auto w :
           {"apple", "alias", "broken", "boxes", "dogs", "loved", "making", "running", "stopped", "stories", "absent"})
        search(d, w);
      for (auto n : {11, 12, 13, 32767, 32768, 40959, 40960, 40961}) {
        heapMax = n;
        printf("largest %d html %d\n", n, xp_dictionary_html_ready(heapFree, n));
        search(d, "apple");
      }
      for (auto n : {0u, 4u, 5u, 65536u, 65537u, UINT32_MAX}) {
        DictionaryBuffer b;
        Dictionary::LookupResult r{};
        bool capped = false;
        bool ok = d.readDefinition({n == UINT32_MAX ? n : 31, n, true}, b, &r, false, &capped);
        printf("range %u %d %d %d\n", n, ok, int(r), capped);
        dump("range", b.view());
      }
    });
  trial("stale source length", rebuild);
  trial("reopen and refuse", reopen, true);
  trial("decode append", [] { reuse(false); }, true);
  trial("temporary append", [] { reuse(true); }, true);
  trial("plural", [] {
    fixture();
    card[base + ".idx"].clear();
    card[base + ".dict"] = string(129, 'p');
    for (int i = 0; i < 129; i++) entry("many", i, 1);
    Dictionary d;
    if (prepare(d)) search(d, "many");
  });
  trial("cleanup refusal", [] {
    fixture();
    Dictionary d;
    assert(d.open("Demo"));
    refuseCleanup = true;
    Dictionary::IndexResult result{};
    bool ok = d.buildIndex(nullptr, nullptr, &result);
    printf("remove refused %d %u\n", ok, unsigned(result));
    refuseCleanup = false;
  });
  trial("inline fields", [] {
    fixture();
    card[base + ".ifo"] = "";
    card[base + ".dict"] = string("mabc\0", 5) + string("hxyz\0", 5);
    card[base + ".idx"].clear();
    entry("first", 0, 5);
    entry("second", 5, 5);
    Dictionary d;
    if (prepare(d)) {
      search(d, "first");
      search(d, "second");
    }
  });
  trial("clipped", [] {
    fixture();
    card[base + ".idx"].resize(7);
    Dictionary d;
    if (prepare(d)) search(d, "apple");
  });
  trial("short sidecar", [] {
    fixture();
    Dictionary d;
    assert(prepare(d));
    card[base + ".qidx"].resize(25);
    search(d, "apple");
    card[base + ".qidx"].resize(28, char(255));
    search(d, "apple");
  });
  trial("missing data", [] {
    fixture();
    Dictionary d;
    assert(prepare(d));
    card.erase(base + ".dict");
    search(d, "apple");
  });
  trial("second open", [] {
    fixture();
    Dictionary d;
    assert(prepare(d));
    card[base + ".ifo"] = "idxoffsetbits=64\n";
    bool opened = d.open("Demo");
    printf("reopen %d %d\n", opened, d.isOpen());
  });
  trial("nested and Back", transfer, true);
  trial(
      "reserve failure",
      [] {
        HtmlPages p;
        bool ok = p.reserve(64);
        printf("reserve %d\n", ok);
      },
      true);
  trial("page capacity", pages);
  trial("page history", [] { pageHistory(3); }, true);
  trial("full history", [] { pageHistory(64); }, true);
  trial("overflow history", [] { pageHistory(65); });
  trial("page limits", pageLimits);
  trial("language", language);
  trial("layout", layout);
}
