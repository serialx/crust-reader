#include <ArduinoJson.h>
#include <HalStorage.h>

#include <cassert>

#include "legacy/src/util/PluginHttp.h"

namespace {
bool tracking = false;
size_t active = 0, maximum = 0;
}  // namespace

extern "C" __attribute__((no_instrument_function)) void __cyg_profile_func_enter(void*, void*) {
  if (tracking) {
    ++active;
    if (active > maximum) maximum = active;
  }
}
extern "C" __attribute__((no_instrument_function)) void __cyg_profile_func_exit(void*, void*) {
  if (tracking) --active;
}

size_t check(const std::string& path, const std::string& value, const std::string& expected) {
  const std::string file = "/plugins/demo/save.json";
  oracle::files.erase(file);
  active = maximum = 0;
  tracking = true;
  const bool saved = pluginhttp::saveTokenToFile(file, path, value);
  tracking = false;
  assert(saved == !expected.empty());
  assert(active == 0);
  if (saved) {
    const auto& bytes = oracle::files.at(file);
    if (std::string(bytes.begin(), bytes.end()) != expected)
      fprintf(stderr, "path bytes=%zu: got %.*s expected %s\n", path.size(), static_cast<int>(bytes.size()),
              bytes.data(), expected.c_str());
    assert(std::string(bytes.begin(), bytes.end()) == expected);
  } else {
    assert(!oracle::files.count(file));
  }
  return maximum;
}

bool loadToken(const std::string& file, const std::string& path, std::string& token) {
  pluginhttp::Headers config;
  return pluginhttp::authorize({file, path, {}, token, config}, nullptr, nullptr);
}

void byteRoundTrip() {
  const std::string file = "/plugins/demo/generated.json";
  for (unsigned byte = 0; byte <= 255; ++byte) {
    const std::string text = {'a', static_cast<char>(byte), 'z'};
    JsonDocument old;
    old["nested"]["value"] = text;
    std::string released;
    serializeJson(old, released);
    oracle::files[file] = {released.begin(), released.end()};
    std::string loaded;
    assert(loadToken(file, "nested.value", loaded));
    assert(loaded == text.c_str());
    assert(pluginhttp::saveTokenToFile(file, "nested.value", text));
    const auto& current = oracle::files[file];
    JsonDocument downgrade;
    assert(!deserializeJson(downgrade, current.data(), current.size()));
    const auto saved = downgrade["nested"]["value"].as<JsonString>();
    assert(std::string(saved.c_str(), saved.size()) == text);
    assert(loadToken(file, "nested.value", loaded) && loaded == text.c_str());
  }
  for (const std::string bad :
       {std::string("{'nested':{'value':'x'}}"), std::string("{\"nested\":{\"value\":\"x\"},\"unknown\":\"\xff\"}")}) {
    oracle::files[file] = {bad.begin(), bad.end()};
    std::string value = "previous";
    assert(!loadToken(file, "nested.value", value) && value.empty());
  }
  for (const size_t n : {340, 341}) {
    const std::string input(n, '\x01');
    assert(pluginhttp::saveTokenToFile(file, "v", input) == (n == 340));
    assert(oracle::files[file].size() == 2048);
    std::string loaded;
    assert(loadToken(file, "v", loaded));
    assert(loaded == std::string(340, '\x01'));
  }
}

extern "C" void xp_test_fail_allocation_after(size_t count);
extern "C" size_t xp_test_allocation_attempts();
void saveFailurePreservesFile() {
  const std::string path = "/plugins/demo/save.json";
  const std::string value(180, 'x');
  const std::string previous = R"({"key":"previous"})";
  xp_test_fail_allocation_after(SIZE_MAX);
  assert(pluginhttp::saveTokenToFile(path, "nested.key", value));
  const auto allocations = xp_test_allocation_attempts();
  assert(allocations > 0);
  for (const auto* fault : {"concat", "rewrite"}) {
    oracle::files[path] = {previous.begin(), previous.end()};
    oracle::fault = fault;
    assert(!pluginhttp::saveTokenToFile(path, "nested.key", value));
    oracle::fault.clear();
    const auto& file = oracle::files.at(path);
    assert(std::string(file.begin(), file.end()) == previous);
  }
  for (size_t i = 0; i < allocations; ++i) {
    oracle::files[path] = {previous.begin(), previous.end()};
    xp_test_fail_allocation_after(i);
    const bool saved = pluginhttp::saveTokenToFile(path, "nested.key", value);
    xp_test_fail_allocation_after(SIZE_MAX);
    const auto& file = oracle::files.at(path);
    assert(!saved && std::string(file.begin(), file.end()) == previous);
  }
}
int main() {
  oracle::dirs = {"/plugins", "/plugins/demo"};
  saveFailurePreservesFile();
  for (const std::string file : {"/generated.epub.meta.json", "/plugins/demo/events.jsonl"}) {
    const std::string previous = R"({"old":1})";
    oracle::files[file] = {previous.begin(), previous.end()};
    oracle::fault = "concat";
    assert(!pluginhttp::saveTextFile(file.c_str(), R"({"id":00123})"));
    oracle::fault.clear();
    const auto& saved = oracle::files.at(file);
    assert(std::string(saved.begin(), saved.end()) == previous);
  }
  byteRoundTrip();
  const auto shallow = check("x", "fresh", R"({"x":"fresh"})");
  check("", "fresh", "");
  check("...", "fresh", "");
  check("..a..b.", "q\"\n", R"({"a":{"b":"q\"\n"}})");
  check("0.01", "", R"({"0":{"01":""}})");
  check("q\".\\\n", "\b\f\r\t", R"({"q\"":{"\\\n":"\b\f\r\t"}})");
  check(std::string("a\0b.c", 5), std::string("v\0z", 3), R"({"a\u0000b":{"c":"v\u0000z"}})");
  check("한.é", "값", R"({"한":{"é":"값"}})");
  for (const size_t depth : {256, 384, 512, 2048}) {
    std::string path = "x", expected;
    for (size_t i = 1; i < depth; ++i) path += ".x";
    for (size_t i = 0; i < depth; ++i) expected += R"({"x":)";
    expected += R"("fresh")";
    expected.append(depth, '}');
    const auto deep = check(path, "fresh", expected.size() <= 2048 ? expected : "");
    printf("token path depth=%zu bytes=%zu call_depth=%zu shallow=%zu\n", depth, expected.size(), deep, shallow);
    fflush(stdout);
    // A recursive serializer fails this bound even on hosts with large stacks.
    assert(deep <= shallow + 4);
  }
}
