#include <BufferedFile.h>
#include <ObfuscationUtils.h>
#include <Serialization.h>

#include <cstdint>
#include <iostream>
#include <stdexcept>
#include <string_view>
#include <tuple>

#include "../credential_integrity/CredentialIntegrity.h"
#include "../support/CredentialStores.h"
#include "../support/RecentOracle.h"
#include "../support/StateSnapshot.h"
#include "../support/StoreWire.h"
#include "CrossPointSettings.h"
#include "CrossPointState.h"
#ifdef XP_SYNC_DEVICE
#include "SyncDevice.h"
using KOReaderCredentialStore = DeviceSync;
#define KOREADER_STORE DeviceSync::getInstance()
#else
#include "KOReaderCredentialStore.h"
#endif
#include "../support/WifiCredentialStore.h"
#include "StoreTestBoard.h"
#include "Strings.h"
#include "network/LcpDeviceStore.h"

extern "C" {
// The host base64 object reads a full 64-bit mbedtls_ct_uint_t.
volatile uint64_t mbedtls_ct_zero = 0;
}

extern "C" void xp_test_fail_allocation_after(size_t);
extern "C" size_t xp_test_allocation_attempts();
extern "C" bool xp_wifi_store_add(XpStoreBytes, XpStoreBytes);
extern "C" bool xp_wifi_store_remove(XpStoreBytes);
extern "C" bool xp_test_wifi_read(const XpStoreJsonOps*);
extern "C" void xp_test_wifi_emit(const XpStoreJsonOps*);
extern "C" bool xp_test_wifi_save();
extern "C" void xp_test_wifi_last(XpStoreBytes);
namespace {
struct WifiOracle {
  static WifiOracle& getInstance() {
    static WifiOracle oracle;
    return oracle;
  }
  static const char* getFilePath() { return wifi_store::path; }
  static bool loadFromFile() { return xp_wifi_store_load(); }
  static bool saveToFile() { return xp_test_wifi_save(); }
  static void toJson(const XpStoreJsonOps& ops) { xp_test_wifi_emit(&ops); }
  static bool fromJson(const XpStoreJsonOps& ops) { return xp_test_wifi_read(&ops); }
  static bool addCredential(std::string_view key, std::string_view pass) {
    return xp_wifi_store_add(wifi_store::bytes(key), wifi_store::bytes(pass));
  }
  static bool removeCredential(std::string_view key) { return xp_wifi_store_remove(wifi_store::bytes(key)); }
  static constexpr auto findCredential = wifi_store::findCredential;
  static constexpr auto getLastConnectedSsid = wifi_store::getLastConnectedSsid;
  static bool hasSavedCredential(std::string_view key) { return findCredential(key).has_value(); }
  static void setLastConnectedSsid(std::string_view key) { xp_test_wifi_last(wifi_store::bytes(key)); }
};
template <class T>
std::string snapshot(const T& store) {
  return wire_test::write([&](const auto& ops) { store.toJson(ops); });
}
std::string snapshot(const CrossPointState&) { return stateSnapshot(); }
template <typename T>
void roundTrip(const std::string& input, JsonDocument& result) {
  auto& store = T::getInstance();
  JsonDocument empty;
  deserializeJson(empty, "{}");
  if constexpr (std::is_same_v<T, CrossPointState>) {
    store_test::files[T::getFilePath()] = "{}";
    if (!store.loadFromFile()) throw std::runtime_error("state reset");
  } else {
    wire_test::load(store, empty.as<JsonVariantConst>());
  }
  store_test::logs.clear();
  store_test::io.clear();
  store_test::files.clear();
  store_test::files[T::getFilePath()] = input;
  result["before"] = snapshot(store);
  result["ok"] = store.loadFromFile();
  result["state"] = snapshot(store);
  result["file"] = static_cast<std::string>(store_test::files[T::getFilePath()]);
}
template <typename T>
void checkSaveAllocationFailure() {
  auto& store = T::getInstance();
  const auto path = T::getFilePath();
  String::appendCalls = 0;
  if (!store.saveToFile()) throw std::runtime_error(path);
  const int calls = String::appendCalls;
  const std::string complete = store_test::files[path];
  if (calls < 2) throw std::runtime_error(path);
  // Deny every output append, including those made by native secret encoding.
  const String previous = R"({"previous":true})";
  for (int index = 0; index < calls; ++index) {
    store_test::files[path] = previous;
    store_test::io.clear();
    String::appendCalls = 0;
    String::failAppendAt = index;
    const bool saved = store.saveToFile();
    String::failAppendAt = -1;
    if (saved || store_test::files[path] != previous ||
        std::find(store_test::io.begin(), store_test::io.end(), std::string("writeFile:") + path) !=
            store_test::io.end())
      throw std::runtime_error(std::string("failed save touched ") + path);
  }
  for (size_t n = 0; n < complete.size(); ++n) {
    store_test::files[path] = complete.substr(0, n);
    if (store.loadFromFile() || snapshot(store) != complete)
      throw std::runtime_error(std::string("partial load applied to ") + path);
  }
}
// A failed allocation cannot replace live rows or write a partial document.
void checkRecentAllocations() {
  const auto path = recent_books::PATH;
  const String complete = store_test::files[path];
  xp_test_fail_allocation_after(SIZE_MAX);
  if (!xp_recent_load()) throw std::runtime_error("recent baseline load");
  const auto attempts = xp_test_allocation_attempts();
  if (!attempts) throw std::runtime_error("recent allocator not instrumented");
  for (size_t i = 0; i < attempts; ++i) {
    store_test::files[path] = "{}";
    if (!xp_recent_load()) throw std::runtime_error("recent reset");
    store_test::files[path] = complete;
    xp_test_fail_allocation_after(i);
    const bool ok = xp_recent_load();
    xp_test_fail_allocation_after(SIZE_MAX);
    if (ok || recent_books::count() || store_test::files[path] != complete)
      throw std::runtime_error("partial recent load");
  }
  if (!xp_recent_load()) throw std::runtime_error("recent restore");
  xp_test_fail_allocation_after(0);
  recent_books::addBook("/other", "title", "", "");
  xp_test_fail_allocation_after(SIZE_MAX);
  if (recent_books::count() != 1 || recent_books::at(0)->path != "/sample.epub" || store_test::files[path] != complete)
    throw std::runtime_error("partial recent add");
}
void checkWifiAllocations() {
  const auto path = wifi_store::path;
  auto& store = WifiOracle::getInstance();
  const String complete = store_test::files[path];
  xp_test_fail_allocation_after(SIZE_MAX);
  if (!store.loadFromFile()) throw std::runtime_error("Wi-Fi baseline load");
  const auto attempts = xp_test_allocation_attempts();
  if (!attempts) throw std::runtime_error("Wi-Fi allocator not instrumented");
  for (size_t i = 0; i < attempts; ++i) {
    store_test::files[path] = "{}";
    if (!store.loadFromFile()) throw std::runtime_error("Wi-Fi reset");
    store_test::files[path] = complete;
    xp_test_fail_allocation_after(i);
    const bool ok = store.loadFromFile();
    xp_test_fail_allocation_after(SIZE_MAX);
    if (ok || xp_wifi_store_count() || store_test::files[path] != complete)
      throw std::runtime_error("partial Wi-Fi load");
  }
  if (!store.loadFromFile()) throw std::runtime_error("Wi-Fi restore");
  store_test::files[path] = "previous";
  xp_test_fail_allocation_after(0);
  const bool saved = store.saveToFile();
  xp_test_fail_allocation_after(SIZE_MAX);
  if (saved || store_test::files[path] != "previous") throw std::runtime_error("partial Wi-Fi save");
}
void checkReleasedSettingsStrings() {
  // v1.1.1 JsonSettingsIO::saveSettings assigned these two fixed buffers to the document.
  for (const char* key : {"opdsServerUrl", "opdsUsername"}) {
    for (int i = 1; i <= 255; ++i) {
      char value[] = {'a', static_cast<char>(i), 'z', 0};
      JsonDocument old;
      old[key] = value;
      old["wordSpacing"] = 130;
      std::string file;
      serializeJson(old, file);
      auto& settings = CrossPointSettings::getInstance();
      settings.wordSpacing = 100;
      store_test::files[settings.getFilePath()] = file;
      if (!settings.loadFromFile() || settings.wordSpacing != 130)
        throw std::runtime_error(std::string("v1.1.1 settings field ") + key);
    }
  }
}
void actions(JsonDocument& result, bool failWrite) {
  JsonDocument empty;
  deserializeJson(empty, "{}");
  auto& recent = RecentOracle::getInstance();
  auto& wifi = WifiOracle::getInstance();
  auto& opds = OpdsServerStore::getInstance();
  auto& tokens = OpdsTokenStore::getInstance();
  wire_test::load(recent, empty.as<JsonVariantConst>());
  wire_test::load(wifi, empty.as<JsonVariantConst>());
  wire_test::load(opds, empty.as<JsonVariantConst>());
  wire_test::load(tokens, empty.as<JsonVariantConst>());
  store_test::logs.clear();
  store_test::io.clear();
  store_test::files.clear();
  store_test::failWrite = failWrite;
  JsonArray steps = result["steps"].to<JsonArray>();
  auto record = [&](const char* operation, bool ok, const auto& store) {
    JsonObject entry = steps.add<JsonObject>();
    entry["op"] = operation;
    entry["ok"] = ok;
    JsonDocument doc;
    wire_test::save(store, doc);
    std::string text;
    serializeJson(doc, text);
    entry["state"] = text;
    entry["file"] = static_cast<std::string>(store_test::files[store.getFilePath()]);
  };
  for (int i = 0; i < 12; ++i) {
    std::string path = "/book" + std::to_string(i);
    store_test::files[path] = "exists";
    recent.addBook(path, "title", "author", "/old/cover");
    record("recent-add", true, recent);
  }
  recent.addBook("/book5", "new", "writer", "/old/cover");
  record("recent-reorder", true, recent);
  recent.updateBook("/book6", "newer", "a", "c");
  record("recent-update", true, recent);
  recent.updateBook("/absent", "unused", "a", "c");
  record("recent-absent", true, recent);
  recent.updatePath("/book5", "/renamed", "/old", "/new");
  record("recent-path", true, recent);
  record("recent-prune", recent.pruneMissing(), recent);
  record("recent-remove", recent.removeByPath("/book6"), recent);
  record("recent-missing-remove", recent.removeByPath("/absent"), recent);
  for (int i = 0; i < 10; ++i) record("wifi-add", wifi.addCredential("ssid" + std::to_string(i), "password"), wifi);
  record("wifi-update", wifi.addCredential("ssid0", "changed"), wifi);
  wifi.setLastConnectedSsid("ssid0");
  record("wifi-last", true, wifi);
  wifi.setLastConnectedSsid("ssid0");
  record("wifi-same-last", true, wifi);
  record("wifi-remove", wifi.removeCredential("ssid0"), wifi);
  record("wifi-missing", wifi.removeCredential("absent"), wifi);
  result["wifi-found"] = wifi.findCredential("ssid1").has_value();
  result["wifi-missing"] = wifi.findCredential("absent").has_value();
  for (int i = 0; i < 10; ++i) {
    OpdsServer server;
    server.name = std::to_string(i);
    server.url = "https://server/" + server.name;
    server.password = "secret";
    record("opds-add", opds.addServer(server), opds);
  }
  OpdsServer changed;
  changed.name = "changed";
  changed.customHeaders[0] = {"X", "value"};
  record("opds-update", opds.updateServer(0, changed), opds);
  record("opds-bounds", opds.updateServer(99, changed), opds);
  record("opds-remove", opds.removeServer(0), opds);
  for (int i = 0; i < 10; ++i) record("token-add", tokens.put(std::to_string(i), {"access", "refresh", "url"}), tokens);
  record("token-same", tokens.put("9", {"access", "refresh", "url"}), tokens);
  record("token-update", tokens.put("9", {"access2", "refresh", "url"}), tokens);
  record("token-clear", tokens.put("9", {}), tokens);
  record("token-missing-clear", tokens.put("missing", {}), tokens);
  result["token-found"] = tokens.get("8").accessToken;
  result["token-missing"] = tokens.get("0").accessToken;
  store_test::failWrite = false;
}

void scaling(JsonDocument& result, const std::string& kind, size_t count) {
  JsonDocument doc;
  const bool wifi = kind == "scaling-wifi-invalid";
  auto rows = doc[wifi ? "credentials" : "tokens"].to<JsonArray>();
  for (size_t i = 0; i < count; ++i) {
    if (kind == "scaling-tokens-null") {
      rows.add(nullptr);
    } else {
      auto row = rows.add<JsonObject>();
      if (wifi)
        row["password_len"] = -1;
      else
        row["url"] = "";
    }
  }
  auto valid = rows.add<JsonObject>();
  valid[wifi ? "ssid" : "url"] = "valid";
  JsonDocument saved;
  store_test_list_steps = 0;
  if (wifi) {
    auto& store = WifiOracle::getInstance();
    wire_test::load(store, doc.as<JsonVariantConst>());
    result["steps"] = store_test_list_steps;
    wire_test::save(store, saved);
    result["valid"] = saved["credentials"].size() == 1 && saved["credentials"][0]["ssid"] == "valid";
  } else {
    auto& store = OpdsTokenStore::getInstance();
    wire_test::load(store, doc.as<JsonVariantConst>());
    result["steps"] = store_test_list_steps;
    wire_test::save(store, saved);
    result["valid"] = saved["tokens"].size() == 1 && saved["tokens"][0]["url"] == "valid";
  }
  std::string bytes;
  serializeJson(saved, bytes);
  result["state"] = bytes;
}

void buffered(JsonDocument& result, size_t capacity, bool failAlloc, bool shortIo) {
  store_test::failAlloc = failAlloc;
  HalFile file;
  file.open();
  file.writeLimit = shortIo ? 3 : SIZE_MAX;
  {
    serialization::BufferedFileWriter out(file, capacity);
    out.write("abcdef", 6);
    out.write("g", 1);
    out.write("hijk", 4);
    result["writePos"] = out.position();
    result["writeOk"] = out.flush();
  }
  file.pos = 0;
  file.readLimit = shortIo ? 2 : -1;
  serialization::BufferedFileReader in(file, capacity);
  JsonArray actions = result["actions"].to<JsonArray>();
  for (size_t target : {size_t(0), size_t(2), size_t(8), size_t(1), size_t(11)}) {
    actions.add(in.seek(target));
    char data[8] = {};
    const auto got = in.read(data, sizeof(data));
    actions.add(std::string(data, got));
    actions.add(in.position());
  }
  file.failSeek = true;
  actions.add(in.seek(100));
  actions.add(in.position());
  result["bytes"] = std::string(file.bytes.begin(), file.bytes.end());
}
void recentDisplayText(JsonDocument& result) {
  auto& recent = RecentOracle::getInstance();
  std::string first = "/book-\xff", second = "/book-\xfe";
  store_test::files[first] = "one";
  store_test::files[second] = "two";
  recent.addBook(first, "title-\xff", "author-\xff", first);
  recent.addBook(second, "title-\xfe", "author-\xfe", second);
  recent.addBook(first, "title-\xff", "new-\xfe", first);
  recent.loadFromFile();
  if (recent_books::count() != 2 || recent_books::at(2)) throw std::runtime_error("recent count");
  const RecentBook rows[] = {*recent_books::at(0), *recent_books::at(1)};
  result["valid"] = rows[0].path == first && rows[1].path == second && rows[0].coverBmpPath == first &&
                    rows[1].coverBmpPath == second && rows[0].title == "title-�" && rows[1].title == rows[0].title &&
                    rows[0].author == "new-�" && rows[1].author == "author-�";
}
void wifiBorrowed(JsonDocument& result, size_t length) {
  auto& wifi = WifiOracle::getInstance();
  JsonDocument empty;
  deserializeJson(empty, "{}");
  wire_test::load(wifi, empty.as<JsonVariantConst>());
  std::string key(length + 2, 'k'), password(length + 2, 'p');
  key.front() = '!';
  key.back() = '?';
  password.front() = '!';
  password.back() = '?';
  if (length > 4) key[3] = '\0';
  const std::string_view keyLoan(key.data() + 1, length);
  const std::string_view passwordLoan(password.data() + 1, length);
  const std::string expectedKey(keyLoan), expectedPassword(passwordLoan);
  const auto require = [](bool valid) {
    if (!valid) throw std::runtime_error("borrowed Wi-Fi key/password contract");
  };
  require(wifi.addCredential(keyLoan, passwordLoan));
  require(wifi.hasSavedCredential(keyLoan));
  const auto copy = wifi.findCredential(keyLoan);
  require(copy && copy->ssid == expectedKey && copy->password == expectedPassword);
  wifi.setLastConnectedSsid(keyLoan);
  require(wifi.getLastConnectedSsid() == expectedKey);
  key.assign(key.size(), 'x');
  password.assign(password.size(), 'y');
  const std::string_view ownedKey(expectedKey);
  const auto retained = wifi.findCredential(ownedKey);
  require(retained && retained->password == expectedPassword);
  require(!wifi.findCredential(std::string_view(expectedKey.data(), length - 1)));
  require(wifi.removeCredential(ownedKey));
  require(!wifi.hasSavedCredential(ownedKey));
  require(wifi.getLastConnectedSsid().empty());
  result["valid"] = true;
}
}  // namespace
extern "C" void xp_test_ko_save();

static void checkEditorSave() {
  auto& store = KOREADER_STORE;
  const auto path = store.getFilePath();
  const String previous = "{}";
  for (size_t n : {0, 1, 47, 48, 49, 64}) {
    store.setCredentials("generated", std::string(n, 'a'));
    store.setServerUrl(n ? "invalid url" : "");
    store.setCustomHeader(0, "X-Test", std::string(n * 2, 'b'));
    store.setCustomHeader(1, "X-Empty", "");
    store_test::io.clear();
    if (!store.saveToFile()) throw std::runtime_error(path);
    const auto expected = store_test::files[path];
    const auto operations = store_test::io;
    store_test::files[path] = previous;
    store_test::io.clear();
    xp_test_fail_allocation_after(SIZE_MAX);
    xp_test_ko_save();
    const auto attempts = xp_test_allocation_attempts();
    if (store_test::files[path] != expected || store_test::io != operations)
      throw std::runtime_error("editor save differs");
    if (n && !attempts) throw std::runtime_error("encoder allocation missing");
    for (size_t i = 0; i < attempts; ++i) {
      store_test::files[path] = previous;
      xp_test_fail_allocation_after(i);
      xp_test_ko_save();
      xp_test_fail_allocation_after(SIZE_MAX);
      if (store_test::files[path] != previous) throw std::runtime_error("failed editor save touched file");
    }
  }
}

extern "C" bool xp_test_opds_reload();
extern "C" bool xp_test_opds_put(size_t, const XpStoreBytes*);
extern "C" bool xp_test_opds_remove(size_t);

// Run the same operations twice against the same vector, device codec and
// fake SD. Compare each operation, including failed writes, without logging
// any stored field or file content.
static void checkOpdsVisits() {
  using namespace store_test;
  auto& store = OpdsServerStore::getInstance();
  const auto path = OpdsServerStore::getFilePath();
  auto visit = [&](bool rust, bool fail) {
    using Step = std::tuple<bool, std::vector<std::string>, String, size_t>;
    std::vector<Step> steps;
    files.clear();
    files[path] = R"({"servers":[{"name":"test","url":"test","password":"legacy"}]})";
    io.clear();
    failWrite = fail;
    auto record = [&](bool ok) {
      steps.emplace_back(ok, io, files[path], store.getCount());
      io.clear();
    };
    auto reload = [&] { record(rust ? xp_test_opds_reload() : store.loadFromFile()); };
    reload();
    OpdsServer row;
    row.name = "row";
    row.url = "catalog";
    row.username = "test";
    row.password.assign(97, 'x');
    row.customHeaders[0] = {"A", "a:b"};
    row.customHeaders[1] = {"B", "v"};
    auto put = [&](size_t index) {
      const auto b = [](const std::string& s) {
        return XpStoreBytes{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
      };
      const XpStoreBytes fields[]{b(row.name),
                                  b(row.url),
                                  b(row.username),
                                  b(row.password),
                                  b(row.customHeaders[0].name),
                                  b(row.customHeaders[0].value),
                                  b(row.customHeaders[1].name),
                                  b(row.customHeaders[1].value)};
      record(rust ? xp_test_opds_put(index, fields)
                  : (index == SIZE_MAX ? store.addServer(row) : store.updateServer(index, row)));
    };
    put(0);
    put(42);
    for (unsigned i = 0; i < 8; ++i) put(SIZE_MAX);
    reload();
    for (size_t index : {0u, 42u}) record(rust ? xp_test_opds_remove(index) : store.removeServer(index));
    reload();
    failWrite = false;
    return steps;
  };
  for (bool fail : {false, true}) {
    const auto native = visit(false, fail);
    if (native != visit(true, fail)) throw std::runtime_error("OPDS visit file or operation mismatch");
  }
}

extern "C" bool xp_test_opds_tokens_put(const XpStoreBytes*);
extern "C" bool xp_test_opds_tokens_get(XpStoreBytes, void*, void (*)(void*, uint32_t, XpStoreBytes));
extern "C" bool xp_test_lcp_passphrase_put(XpStoreBytes, XpStoreBytes);
extern "C" bool xp_test_lcp_passphrase_get(XpStoreBytes, void*, void (*)(void*, uint32_t, XpStoreBytes));
extern "C" bool xp_test_lcp_device(XpStoreBytes, XpStoreBytes, void*, void (*)(void*, uint32_t, XpStoreBytes));

// The OPDS browser's credential writes: OPDS_TOKENS.put(tokenKey(), tokens)
// in persistTokens and LCP_PASSPHRASES.put(provider, hex) after an unlock,
// against settings/browser.rs on the same native vectors, device codec and
// fake SD. Each input line is one case: hex-encoded seed and case writes.
// Both sides start from the same files. After every write the two files,
// the storage calls, the result and the read-back must match byte for byte.
// Nothing here prints a stored value.
static std::string unhex(const std::string& h) {
  std::string out;
  for (size_t i = 0; i + 1 < h.size(); i += 2) out.push_back(static_cast<char>(std::stoi(h.substr(i, 2), nullptr, 16)));
  return out;
}
static void checkOpdsCredentials(const std::string& line, JsonDocument& result) {
  using namespace store_test;
  JsonDocument doc;
  if (deserializeJson(doc, line)) throw std::runtime_error("bad credential case");
  auto& tokens = OpdsTokenStore::getInstance();
  auto& passphrases = LcpPassphraseStore::getInstance();
  const std::string tokenPath = OpdsTokenStore::getFilePath();
  const std::string passPath = LcpPassphraseStore::getFilePath();
  using Op = std::vector<std::string>;
  const auto ops = [&](const char* key) {
    std::vector<Op> out;
    for (JsonArrayConst row : doc[key].as<JsonArrayConst>()) {
      Op op;
      for (JsonVariantConst v : row) op.push_back(unhex(v.as<std::string>()));
      out.push_back(std::move(op));
    }
    return out;
  };
  const auto seed = ops("seed");
  const auto writes = ops("writes");
  const auto b = [](const std::string& s) {
    return XpStoreBytes{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
  };
  const auto apply = [&](const Op& op, bool rust) -> bool {
    if (op.size() == 4) {
      if (!rust) return tokens.put(op[0], {op[1], op[2], op[3]});
      const XpStoreBytes values[] = {b(op[0]), b(op[1]), b(op[2]), b(op[3])};
      return xp_test_opds_tokens_put(values);
    }
    if (!rust) return passphrases.put(op[0], op[1]);
    return xp_test_lcp_passphrase_put(b(op[0]), b(op[1]));
  };
  const auto readBack = [&](const Op& op, bool rust) {
    std::vector<std::string> out;
    const auto collect = +[](void* ctx, uint32_t, XpStoreBytes v) {
      static_cast<std::vector<std::string>*>(ctx)->emplace_back(reinterpret_cast<const char*>(v.data), v.len);
    };
    if (op.size() == 4) {
      if (!rust) {
        const auto t = tokens.get(op[0]);
        return std::vector<std::string>{t.accessToken, t.refreshToken, t.refreshUrl};
      }
      if (!xp_test_opds_tokens_get(b(op[0]), &out, collect)) out.push_back("<failed>");
      return out;
    }
    if (!rust) return std::vector<std::string>{passphrases.get(op[0])};
    if (!xp_test_lcp_passphrase_get(b(op[0]), &out, collect)) out.push_back("<failed>");
    return out;
  };
  // A missing file leaves the rows as they were; start each side empty.
  const auto boot = [&] {
    JsonDocument empty;
    deserializeJson(empty, "{}");
    wire_test::load(tokens, empty.as<JsonVariantConst>());
    wire_test::load(passphrases, empty.as<JsonVariantConst>());
    tokens.loadFromFile();
    passphrases.loadFromFile();
  };
  // Seed files written by the native stores, so both sides read the same
  // documents at boot.
  files.clear();
  failWrite = false;
  boot();
  for (const auto& op : seed) apply(op, false);
  const auto seeded = files;
  using Step =
      std::tuple<bool, std::vector<std::string>, String, String, std::vector<std::string>, std::string, std::string>;
  size_t steps = 0;
  for (bool fail : {false, true}) {
    std::vector<Step> sides[2];
    for (bool rust : {false, true}) {
      files = seeded;
      failWrite = false;
      boot();
      io.clear();
      failWrite = fail;
      for (const auto& op : writes) {
        const bool ok = apply(op, rust);
        // The in-memory rows as well: a failed write keeps them changed.
        const auto state = [](const auto& store) { return wire_test::write([&](auto& o) { store.toJson(o); }); };
        sides[rust].emplace_back(ok, io, files[tokenPath], files[passPath], readBack(op, rust), state(tokens),
                                 state(passphrases));
        io.clear();
      }
      failWrite = false;
    }
    if (sides[0] != sides[1]) throw std::runtime_error("OPDS credential file or operation mismatch");
    steps += sides[0].size();
  }
  result["valid"] = true;
  result["writes"] = steps;
}

// LcpDevice.cpp's identity file: LcpDeviceStore::saveToFile and
// loadFromFile against browser.rs Device::save and Device::load. A case is
// {"save": [id, private]} or {"load": file or null, "prior": [id, private]},
// hex encoded. Compares the file, storage calls, result and fields.
static void checkLcpDevice(const std::string& line, JsonDocument& result) {
  using namespace store_test;
  JsonDocument doc;
  if (deserializeJson(doc, line)) throw std::runtime_error("bad device case");
  auto& store = lcpdevice::LcpDeviceStore::getInstance();
  const std::string path = lcpdevice::LcpDeviceStore::getFilePath();
  const auto b = [](const std::string& s) {
    return XpStoreBytes{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
  };
  const auto collect = +[](void* ctx, uint32_t, XpStoreBytes v) {
    static_cast<std::vector<std::string>*>(ctx)->emplace_back(reinterpret_cast<const char*>(v.data), v.len);
  };
  using Step = std::tuple<bool, std::vector<std::string>, bool, String, std::vector<std::string>>;
  for (bool fail : {false, true}) {
    Step sides[2];
    for (bool rust : {false, true}) {
      files.clear();
      io.clear();
      std::vector<std::string> fields;
      bool ok;
      if (doc["save"].is<JsonArrayConst>()) {
        const auto id = unhex(doc["save"][0].as<std::string>());
        const auto priv = unhex(doc["save"][1].as<std::string>());
        failWrite = fail;
        if (rust) {
          ok = xp_test_lcp_device(b(id), b(priv), nullptr, nullptr);
        } else {
          store.deviceId = id;
          store.privHex = priv;
          ok = store.saveToFile();
        }
        // Read the saved document back over other fields.
        failWrite = false;
        const std::string other = "prior";
        if (rust) {
          std::vector<std::string> back;
          fields.push_back(xp_test_lcp_device(b(other), b(other), &back, collect) ? "1" : "0");
          fields.insert(fields.end(), back.begin(), back.end());
        } else {
          store.deviceId = store.privHex = other;
          fields.push_back(store.loadFromFile() ? "1" : "0");
          fields.push_back(store.deviceId);
          fields.push_back(store.privHex);
        }
      } else {
        if (!doc["load"].isNull()) files[path] = unhex(doc["load"].as<std::string>()).c_str();
        const auto id = unhex(doc["prior"][0].as<std::string>());
        const auto priv = unhex(doc["prior"][1].as<std::string>());
        failRead = fail;
        if (rust) {
          ok = xp_test_lcp_device(b(id), b(priv), &fields, collect);
        } else {
          store.deviceId = id;
          store.privHex = priv;
          ok = store.loadFromFile();
          fields = {store.deviceId, store.privHex};
        }
      }
      failWrite = failRead = false;
      sides[rust] = {ok, io, files.contains(path), files[path], fields};
    }
    if (sides[0] != sides[1]) throw std::runtime_error("LCP device file or operation mismatch");
  }
  result["valid"] = true;
}

int main(int argc, char** argv) {
  // Rows of the golden list that some boards do not have.
  store_test::facts = store_test::bit(XP_SETTINGS_TOUCH) | store_test::bit(XP_SETTINGS_VECTOR_BUILD);
  if (argc != 2) return 2;
  const std::string kind = argv[1];
  std::string input;
  while (std::getline(std::cin, input)) {
    store_test::logs.clear();
    store_test::io.clear();
    JsonDocument result;
    if (kind == "opds-credentials") {
      checkOpdsCredentials(input, result);
    } else if (kind == "lcp-device") {
      checkLcpDevice(input, result);
    } else if (kind == "opds-visits") {
      checkOpdsVisits();
      result["valid"] = true;
    } else if (kind == "released-settings") {
      checkReleasedSettingsStrings();
      checkReleasedFields();
      result["valid"] = true;
    } else if (kind == "failed-save") {
      RecentOracle::getInstance().addBook("/sample.epub", "title", "author", "/generated/cover");
      WifiOracle::addCredential("generated", "sample");
      OpdsServer server;
      server.name = "generated";
      server.password = "sample";
      OpdsServerStore::getInstance().addServer(server);
      OpdsTokenStore::getInstance().put("generated", {"sample", "refresh", "url"});
      LcpPassphraseStore::getInstance().put("generated", "1234");
      lcpdevice::LcpDeviceStore::getInstance().privHex = "1234";
      KOReaderCredentialStore::getInstance().setCredentials("generated", "sample");
      checkSaveAllocationFailure<CrossPointSettings>();
      checkSaveAllocationFailure<CrossPointState>();
      checkRecentAllocations();
      checkSaveAllocationFailure<RecentOracle>();
      checkWifiAllocations();
      checkSaveAllocationFailure<WifiOracle>();
      checkSaveAllocationFailure<OpdsServerStore>();
      checkSaveAllocationFailure<OpdsTokenStore>();
      checkSaveAllocationFailure<LcpPassphraseStore>();
      checkSaveAllocationFailure<lcpdevice::LcpDeviceStore>();
      checkSaveAllocationFailure<KOReaderCredentialStore>();
      checkEditorSave();
      result["valid"] = true;
    } else if (kind == "recent-display") {
      recentDisplayText(result);
    } else if (kind == "wifi-borrowed") {
      wifiBorrowed(result, std::stoul(input));
    } else if (kind.starts_with("scaling-")) {
      scaling(result, kind, std::stoul(input));
    } else if (kind == "reader-layout") {
      auto& settings = CrossPointSettings::getInstance();
      settings.lineSpacing = CrossPointSettings::LINE_SPACING_120;
      roundTrip<CrossPointSettings>(input, result);
      result["multiplier"] = settings.getReaderLineCompression();
    } else if (kind == "settings" || kind == "settings-home") {
      store_test::hasHome = kind == "settings-home";
      roundTrip<CrossPointSettings>(input, result);
    } else if (kind == "state")
      roundTrip<CrossPointState>(input, result);
    else if (kind == "recent")
      roundTrip<RecentOracle>(input, result);
    else if (kind == "wifi")
      roundTrip<WifiOracle>(input, result);
    else if (kind == "opds")
      roundTrip<OpdsServerStore>(input, result);
    else if (kind == "tokens")
      roundTrip<OpdsTokenStore>(input, result);
    else if (kind == "obf") {
      bool ok = false, tooLong = false;
      auto data = obfuscation::deobfuscateFromBase64(input.c_str(), 64, &ok, &tooLong);
      result["ok"] = ok;
      result["tooLong"] = tooLong;
      result["encoded"] = static_cast<std::string>(obfuscation::obfuscateToBase64(data));
      result["crc"] = credential_integrity::crc32(data);
    } else if (kind == "actions") {
      actions(result, input == "1");
    } else if (kind == "buffer") {
      const auto n = std::stoul(input);
      buffered(result, n / 4, n & 1, n & 2);
    } else
      return 2;
    JsonArray logs = result["logs"].to<JsonArray>();
    for (const auto& log : store_test::logs) logs.add(log);
    JsonArray io = result["io"].to<JsonArray>();
    for (const auto& op : store_test::io) io.add(op);
    std::string out;
    serializeJson(result, out);
    std::cout << out << '\n';
  }
}
