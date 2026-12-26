#pragma once
#include "../../files1/order.h"
#include "StringUtils.h"

#ifdef XP_TEST_REGISTRY_DISCOVERY
#include "../../dictionary_engine/RegistryDiscovery.h"
#else
// READERS default's 48-byte entry sort has the same median, two-way
// partition, depth limit and strict insertion as the Files pointer sort.
// Preserve identity, even for duplicate names from different roots.
static void boardOrder(std::vector<DictionaryEntry>& entries) {
  if (entries.empty()) return;
  std::vector<const char*> names;
  for (const auto& e : entries) names.push_back(e.name.c_str());
  board::sort(names.data(), names.data() + names.size(),
              [](const char* a, const char* b) { return StringUtils::asciiCaseCmp(a, b) < 0; });
  std::vector<DictionaryEntry> ordered;
  for (auto name : names) {
    auto found = std::find_if(entries.begin(), entries.end(), [name](const auto& e) { return name == e.name.c_str(); });
    assert(found != entries.end());
    ordered.push_back(*found);
  }
  std::copy(ordered.begin(), ordered.end(), entries.begin());
}

#endif

static void traceEntries(const std::vector<DictionaryEntry>& entries) {
  size_t capacity = 8;
  while (capacity < entries.size()) capacity *= 2;
  assert(entries.capacity() == capacity);
  printf("owned %zu capacity %zu\n", entries.size(), capacity + (fault == "capacity"));
  for (const auto& e : entries) {
    dump("owned name", e.name);
    dump("owned stem", e.stem);
  }
}

#include "registry-board.inc"

static uint8_t settingsBytes[153 + 128];
static char* selected() { return reinterpret_cast<char*>(settingsBytes + 153); }
extern "C" uint8_t* xp_settings_record() { return settingsBytes; }
extern "C" int list_rows(size_t pick);
extern "C" bool clip_available();
static std::vector<string> rows;
extern "C" void list_row(size_t i, const char* name) {
  assert(rows.size() == i);
  rows.emplace_back(name);
}
static int settingsRows(size_t pick) {
  rows.clear();
  int index = list_rows(pick);
  if (fault == "tie" && rows.size() == 17) std::swap(rows[0], rows[1]);
  printf("choices %zu selected %d\n", rows.size(), index);
  for (const auto& name : rows) dump("row", name);
  dump("saved", {selected(), 128});
  return index;
}

static void ties(int count) {
  memset(settingsBytes, 0, sizeof(settingsBytes));
  for (int i = 0; i < count; ++i) {
    string name = "abcdef";
    for (int b = 0; b < 6; ++b)
      if (i & (1 << b)) name[b] -= 32;
    folder(i % 2 ? "/dictionaries" : "/.dictionaries", name, "stem" + std::to_string(i));
  }
  int index = settingsRows(2);
  assert(index == 2 && rows.size() == size_t(count));
}
static void changes() {
  memset(settingsBytes, 0, sizeof(settingsBytes));
  folder("/dictionaries", "Choice", "different");
  folder("/.dictionaries", "Choice", "hidden");
  int index = settingsRows(2);
  assert(index == 1 && string(selected()) == "Choice" && clip_available());
  card.erase("/dictionaries/Choice");
  assert(settingsRows(0) == 1 && clip_available());
  card.erase("/.dictionaries/Choice");
  assert(settingsRows(0) == 0);
  bool available = clip_available();
  assert(!available);
  printf("missing %d\n", fault == "selection" ? !available : available);
  folder("/dictionaries", "Renamed", "different");
  assert(settingsRows(0) == 0 && !clip_available());
  assert(string(selected()) == "Choice");
  if (fault == "renamed") strcpy(selected(), "Renamed");
  dump("still selected", selected());
  assert(settingsRows(1) == 1 && clip_available());
}
