#include <xp_plugin.h>

#include <cassert>
#include <cstring>
#include <initializer_list>
#include <string>
#include <vector>

#include "legacy/src/util/PluginDrainBudget.h"
#include "util/PluginEvents.h"

namespace {
constexpr const char* NAMES[] = {"reader.open", "reader.exit", "reader.session", "book.downloaded", "sleep.enter"};
constexpr pluginevents::Event EVENTS[] = {pluginevents::Event::ReaderOpen, pluginevents::Event::ReaderExit,
                                          pluginevents::Event::ReaderSession, pluginevents::Event::BookDownloaded,
                                          pluginevents::Event::SleepEnter};
XpPluginSpan span(const char* s) { return {reinterpret_cast<const uint8_t*>(s), strlen(s)}; }
struct Append {
  uint64_t size;
  bool removed = false;
  uint64_t rollback = 0;
};
struct Emit {
  size_t bytes;
  bool appended = false, oversized = false;
};
// The first root has an empty folder. It still hides the next root's
// plugin of the same name. An existence probe does not deduplicate.
void checkLocations() {
  struct Scan {
    size_t root = 0, index = 0;
    std::vector<std::string> probes, kept;
  } scan;
  const std::string longest(127, 'a');
  const XpPluginLocationOps ops{
      &scan,
      [](void* p, size_t root) {
        auto& s = *static_cast<Scan*>(p);
        s.root = root;
        s.index = 0;
        return root < 2;
      },
      [](void* p) {
        auto& s = *static_cast<Scan*>(p);
        return ++s.index <= (s.root ? 3 : 2);
      },
      [](void*) { return true; },
      [](void* p, char* name, size_t cap) -> size_t {
        assert(cap == 128);
        const auto index = static_cast<Scan*>(p)->index;
        const auto text = index == 3 ? std::string(127, 'a') : index == 2 ? "empty" : ".hidden";
        memcpy(name, text.c_str(), text.size() + 1);
        return text.size();
      },
      [](void* p, const char* path) {
        auto& probes = static_cast<Scan*>(p)->probes;
        probes.emplace_back(path);
        return probes.back().starts_with("/plugins/") && probes.back().ends_with("/device.json");
      },
      [](void* p, XpPluginSpan name, XpPluginSpan dir, bool js, bool device, bool manifest) {
        assert(!js && device && !manifest);
        auto& kept = static_cast<Scan*>(p)->kept;
        for (auto part : {name, dir}) kept.emplace_back(reinterpret_cast<const char*>(part.data), part.len);
      }};
  assert(!xp_plugin_scan(&ops, false));
  const auto path = "/plugins/" + longest;
  const std::vector<std::string> expected{"/.crosspoint/plugins/empty/plugin.js",
                                          "/.crosspoint/plugins/empty/device.json",
                                          "/.crosspoint/plugins/empty/manifest.json",
                                          path + "/plugin.js",
                                          path + "/device.json",
                                          path + "/manifest.json"};
  assert(scan.probes == expected);
  assert(scan.kept == std::vector<std::string>({longest, path}));
  scan = {};
  assert(xp_plugin_scan(&ops, true));
  assert(scan.probes.size() == 5 && scan.probes.back() == "/plugins/empty/device.json" && scan.kept.empty());
}

void checkSequence(const XpPluginSubscriber* table) {
  std::string line;
  const XpPluginEmitOps ops{&line,
                            [](void*) -> uint32_t { return 0; },
                            [](void*) -> int64_t { return 0; },
                            [](void* p, XpPluginSpan part) {
                              static_cast<std::string*>(p)->append(reinterpret_cast<const char*>(part.data), part.len);
                              return true;
                            },
                            [](void*, const XpPluginSubscriber*, size_t) {},
                            [](void*, size_t) { assert(false); }};
  auto emit = [&](XpPluginSequence* sequence, unsigned event, const char* id) {
    line.clear();
    xp_plugin_emit(table, sequence, event, nullptr, 0, &ops);
    assert(line.find(std::string("\"id\":\"00000000-") + id + "\"") != std::string::npos);
  };
  XpPluginSequence own{UINT32_MAX};
  xp_plugin_emit(table, nullptr, 5, nullptr, 0, &ops);
  assert(line.empty());
  emit(nullptr, 0, "1");
  emit(&own, 1, "0");
  emit(nullptr, 3, "2");
  emit(&own, 4, "1");
}
}  // namespace

int main() {
  static uint32_t now = UINT32_MAX - 1;
  pluginevents::DrainBudget timed(0, 4, [] { return now; });
  now = 1;
  assert(timed.beginAttempt());
  now = 2;
  assert(!timed.beginAttempt());
  pluginevents::DrainBudget attempts(2, 0, nullptr);
  assert(attempts.beginAttempt() && attempts.beginAttempt() && !attempts.beginAttempt());
  assert(attempts.timeAvailable());
  static_assert(static_cast<unsigned>(pluginevents::Event::COUNT) == 5);
  static_assert(XP_PLUGIN_MAX_OUTBOX_BYTES == 4096 && XP_PLUGIN_MAX_EVENT_LINE == 512);
  static_assert(XP_PLUGIN_MAX_OUTBOX_BYTES + XP_PLUGIN_MAX_EVENT_LINE == 4608);
  static_assert(XP_PLUGIN_MAX_EVENT_PLUGINS == 8);
  // Released event variables could contain raw card bytes in both names and values.
  for (const unsigned byte : {1u, 7u, 11u, 14u, 31u, 128u, 255u}) {
    const std::string text(1, static_cast<char>(byte));
    const std::string vars = "{\"vars\":{\"" + text + "\":\"" + text + "\"}}";
    XpJsonView root{};
    assert(xp_plugin_saved_document(reinterpret_cast<const uint8_t*>(vars.data()), vars.size(), false, &root));
    for (const std::string& bad : {"{\"id\":\"" + text + "\"}", "{\"vars\":{\"nested\":{\"x\":\"" + text + "\"}}}"}) {
      assert(!xp_plugin_saved_document(reinterpret_cast<const uint8_t*>(bad.data()), bad.size(), false, &root));
    }
  }
  for (unsigned i = 0; i < 5; ++i) {
    assert(static_cast<unsigned>(EVENTS[i]) == i);
    assert(xp_plugin_event(span(NAMES[i])) == static_cast<int>(i));
    assert(strcmp(xp_plugin_event_name(i), NAMES[i]) == 0);
    assert(xp_plugin_event_mask(i) == (1u << i));
  }
  assert(xp_plugin_event(span("unknown")) == -1);
  assert(strcmp(xp_plugin_event_name(5), "") == 0);
  XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS]{};
  const XpPluginSubscriptionOps subscriptions{
      nullptr,
      [](void*) -> size_t { return 1; },
      [](void*, size_t) { return true; },
      [](void*, size_t) { return span("demo"); },
      [](void*, size_t) { return span("/plugins/demo"); },
      [](void*, size_t) {
        return span(
            R"({"events":{"reader.open":{},"reader.exit":{},"reader.session":{},"book.downloaded":{},"sleep.enter":{}}})");
      },
      [](void*) {},
      nullptr};
  auto edited = subscriptions;
  edited.read = [](void*, size_t) {
    return span(R"({"events":{"reader.open":{"connect":true},"reader\u002eopen":{},"reader.exit":{"require_meta":42},)"
                R"("book.downloaded":{"connect":true,"require_meta":"i\u0064"},"sleep.enter":null}})");
  };
  xp_plugin_subscriptions(table, &edited);
  assert(table[0].mask == 25 && table[0].connect_mask == 24);
  assert(table[0].meta_key_hash[3] != 0);
  xp_plugin_subscriptions(table, &subscriptions);
  assert(table[0].meta_key_hash[3] == 0);
  assert(table[0].mask == 31);
  assert(table[0].connect_mask == xp_plugin_event_mask(static_cast<unsigned>(pluginevents::Event::SleepEnter)));
  for (unsigned i = 0; i < 5; ++i) assert(xp_plugin_any(table, i));
  checkLocations();
  checkSequence(table);
  for (size_t size : {size_t{512}, size_t{513}}) {
    Emit state{size};
    XpPluginSequence sequence{};
    const XpPluginEmitOps emit{
        &state,
        [](void*) -> uint32_t { return 0; },
        [](void*) -> int64_t { return 0; },
        [](void*, XpPluginSpan) { return true; },
        [](void* p, const XpPluginSubscriber*, size_t) { static_cast<Emit*>(p)->appended = true; },
        [](void* p, size_t) { static_cast<Emit*>(p)->oversized = true; }};
    const std::string skeleton = R"({"e":"reader.open","id":"00000000-1","ts":0,"vars":{"k":""}})"
                                 "\n";
    const std::string value(size - skeleton.size(), 'a');
    const XpPluginVar var{"k", value.c_str()};
    xp_plugin_emit(table, &sequence, 0, &var, 1, &emit);
    assert(state.appended == (size == 512));
    assert(state.oversized == (size == 513));
  }
  // Exact cap remains writable; cap+1 resets. Rollback must retain all 64 bits.
  for (uint64_t size : {uint64_t{4096}, uint64_t{4097}, (uint64_t{1} << 32) + 4096}) {
    Append state{size};
    const XpPluginOps ops{&state, [](void* p, uint32_t op, uint64_t argument) -> uint64_t {
                            auto& s = *static_cast<Append*>(p);
                            switch (op) {
                              case XP_PLUGIN_FILE_OPEN:
                                return 1;
                              case XP_PLUGIN_FILE_SIZE:
                                return s.size;
                              case XP_PLUGIN_FILE_REMOVE:
                                s.removed = true;
                                s.size = 0;
                                break;
                              case XP_PLUGIN_FILE_TRUNCATE:
                                s.rollback = argument;
                                break;
                            }
                            return 0;
                          }};
    xp_plugin_append(&ops, XP_PLUGIN_MAX_EVENT_LINE);
    assert(state.removed == (size == 4097));
    assert(state.rollback == (state.removed ? 0 : size));
  }
}
