#include <DictionaryRegistry.h>
#include <HalStorage.h>

#include <cassert>
#include <cstring>
#include <memory>

static struct {
  uint8_t padding[153];
  char dictionaryName[128];
} SETTINGS;
extern "C" uint8_t* xp_settings_record() { return reinterpret_cast<uint8_t*>(&SETTINGS); }
extern "C" bool selection_available();
static_assert(sizeof(XpDictionaryRegistry) == 7 * sizeof(uintptr_t));
#include "directory.inc"

static std::vector<size_t> requests;
static size_t refuse;
extern "C" bool xp_test_heap_block(size_t size) {
  requests.push_back(size);
  return requests.size() != refuse;
}

static bool original() {
  alignas(Directory) unsigned char storage[sizeof(Directory)];
  auto* slot = reinterpret_cast<Directory*>(storage);
  XpDictionaryRegistry registry;
  auto* name = setup(slot, &registry);
  bool found = xp_dictionary_registry(&registry, reinterpret_cast<const uint8_t*>(name), strlen(name), false);
  teardown(slot);
  return found;
}

static void check(const std::string& folder, bool available) {
  assert(folder.size() < sizeof(SETTINGS.dictionaryName));
  strcpy(SETTINGS.dictionaryName, folder.c_str());
  size_t count = 0;
  for (refuse = 0; refuse <= count; ++refuse) {
    events.clear();
    requests.clear();
    const bool expected = original();
    const auto calls = events;
    const auto sizes = requests;
    if (refuse == 0) {
      count = sizes.size();
      assert(available == expected);
    }
    events.clear();
    requests.clear();
    assert(selection_available() == expected);
    assert(events == calls && requests == sizes && !readCalls);
    events.push_back("list:extra");
    assert(events != calls);
  }
}

int main() {
  for (auto invalid : {"", ".private", "a/b", "a\\b"}) check(invalid, false);
  for (size_t n = 0; n <= 124; ++n) {
    const auto folder = std::string(n, 'a') + "한";
    auto path = "/dictionaries/" + folder;
    files.clear();
    files["/dictionaries"].directory = true;
    files[path].directory = true;
    files[path + "/book.idx"] = {};
    check(folder, false);
    files[path + "/book.dict"] = {};
    check(folder, true);
    failOpen = path;
    check(folder, false);
    failOpen.clear();
    files[path + "/other.idx"] = {};
    check(folder, false);
  }
}
