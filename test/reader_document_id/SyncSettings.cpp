#include <KOReaderStorage.h>
#include <xp_epub_session.h>

#include <array>
#include <cassert>
#include <string>
#include <vector>

#include "../support/xp_wifi_store.h"

extern "C" bool xp_test_ko_edit(uint8_t, XpAppText, bool, bool);

namespace {
bool failOpen, failWrite, locked;
std::array<std::string, 15> strings;
std::array<uint8_t, 15> numbers;
std::string bytes;
std::vector<unsigned> calls;
XpSyncValue readField(void*, uint32_t field) {
  auto& s = strings.at(field);
  const bool toggle = field == XP_SYNC_STORE_SEND_METADATA || field == XP_SYNC_STORE_SYNC_CLIPPINGS ||
                      field == XP_SYNC_STORE_SYNC_ON_SLEEP;
  const bool text = field <= 2 || (field >= 8 && field <= 11);
  return {text     ? 0u
          : toggle ? 2u
                   : 1u,
          numbers.at(field),
          0,
          {reinterpret_cast<const uint8_t*>(s.data()), s.size()},
          1};
}
bool append(void* p, const uint8_t* v, size_t n) {
  static_cast<std::string*>(p)->append(reinterpret_cast<const char*>(v), n);
  return true;
}
// Compare the editor bytes to the existing serializer with a deterministic fake codec.
std::string reference() {
  XpStoreOutputStorage storage;
  XpStoreJsonOps writer;
  std::string expected;
  xp_store_output(&storage, &expected, append, &writer);
  const XpSyncModel model{nullptr, readField, [](void*, uint32_t, XpSyncValue) {}};
  xp_sync_store_save(&writer, &model, [](void*, XpSyncSpan s) {
    static std::string encoded;
    encoded.assign(4 * ((s.len + 2) / 3), 'A');
    return XpSyncSpan{reinterpret_cast<const uint8_t*>(encoded.data()), encoded.size()};
  });
  assert(xp_store_output_finish(&writer));
  return expected;
}
}  // namespace

const XpWifiStorage XP_WIFI_STORAGE{.key = []() -> const uint8_t* {
                                      static const uint8_t key[6]{};
                                      return key;
                                    },
                                    .encode =
                                        [](uint8_t* out, size_t max, size_t* wrote, const uint8_t*, size_t n) {
                                          *wrote = 4 * ((n + 2) / 3);
                                          assert(*wrote < max);
                                          std::fill_n(out, *wrote, 'A');
                                          return 0;
                                        }};
const KOReaderStorage XP_KO_STORAGE{readField,
                                    [](uint32_t field, uint8_t number, XpSyncSpan text) {
                                      assert(locked);
                                      numbers.at(field) = number;
                                      strings.at(field).assign(reinterpret_cast<const char*>(text.data), text.len);
                                    },
                                    [](void*, XpStoreSink* sink, XpStorePersistOps* ops) {
                                      assert(!locked);
                                      bytes.clear();
                                      *sink = {&bytes, append};
                                      *ops = {nullptr, [](void*, uint32_t op) {
                                                calls.push_back(op);
                                                return op != XP_PERSISTLEAF_WRITE || !failWrite;
                                              }};
                                    },
                                    [](void*, bool ok) { assert(ok != failWrite); }};

void installSyncSettings(XpEpubLeaves& leaves, XpAppRuntime& runtime) {
  runtime.render_lock = []() -> void* {
    assert(!locked);
    locked = true;
    return &locked;
  };
  runtime.render_unlock = [](void* p) {
    assert(p == &locked && locked);
    locked = false;
  };
  leaves.popup_open = []() -> void* { return failOpen ? nullptr : &failOpen; };
  leaves.popup_close = [](void* p) { assert(p == &failOpen); };
  leaves.popup_active = [](void*) -> uint8_t { return 0; };
}
void syncSettingsCases() {
  auto edit = [](uint8_t row, const std::string& value, bool cancel = false, bool rejected = false, bool save = true) {
    calls.clear();
    assert(xp_test_ko_edit(row, {reinterpret_cast<const uint8_t*>(value.data()), value.size()}, cancel, rejected) !=
           failOpen);
    assert(!locked);
    if (cancel || rejected || !save || failOpen) {
      assert(calls.empty());
      return;
    }
    assert((calls == std::vector<unsigned>{XP_PERSISTLEAF_MKDIR, XP_PERSISTLEAF_WRITE}));
    assert(bytes == reference());
  };
  failOpen = true;
  edit(0, "test");
  failOpen = false;
  for (uint8_t row : {0, 1, 2, 4, 5}) {
    edit(row, "ignored", true);
    edit(row, "ignored", false, true);
    assert(strings[row].empty());
    edit(row, row < 3 ? std::string(64, 'x') : " X-Test : value:tail ");
  }
  assert(strings[0].size() == 64 && strings[1].size() == 64);
  assert(strings[8] == "X-Test" && strings[9] == "value:tail" && strings[10] == strings[8] &&
         strings[11] == strings[9]);
  for (const auto& url : {"", "https://", "http://", "invalid url"}) {
    edit(2, url);
    assert(strings[2] == (std::string(url) == "invalid url" ? url : ""));
  }
  edit(3, "");
  edit(3, "", false, false, false);
  for (uint8_t row = 6; row <= 10; ++row) edit(row, "");
  for (uint8_t field : {3, 4, 5, 6, 7, 14}) assert(numbers[field] == 1);
  failWrite = true;
  edit(4, "X-Blank");
  assert(strings[8] == "X-Blank" && strings[9].empty());
  failWrite = false;
}
