// Test-only callers of the retired facade. Every operation sees the same
// Rust rows as setup, the browser and Home. No copied container or file path.
#pragma once
#include <Logging.h>
#include <xp_settings.h>

#include <array>
#include <memory>
#include <string>
#include <string_view>

// Copy the new row before retiring the previous block, as vector::push_back
// did for the old test callers. No shipping code uses this path.
inline void* copyServerRow(void* data, size_t n, size_t capacity, const XpStoreBytes* fields) {
  auto* old = static_cast<std::string*>(data);
  std::allocator<std::string> alloc;
  const bool grow = capacity != 0;
  auto* p = grow ? alloc.allocate(8 * capacity) : old;
  for (size_t j = 0; j < 8; ++j)
    new (p + n * 8 + j) std::string(reinterpret_cast<const char*>(fields[j].data), fields[j].len);
  if (grow && old) {
    std::uninitialized_move_n(old, n * 8, p);
    std::destroy_n(old, n * 8);
    alloc.deallocate(old, n * 8);
  }
  return p;
}
enum class FixtureAction : uint32_t { Save, Read, Emit, Count, Field, Erase, Change, Find, Token };
extern "C" XpStoreBytes xp_test_credential(FixtureAction, uint32_t, size_t, size_t, const XpStoreBytes*,
                                           const XpStoreJsonOps*, decltype(&copyServerRow));
inline XpStoreBytes perform(FixtureAction action, uint32_t id, size_t i = 0, size_t f = 0,
                            const XpStoreBytes* fields = nullptr, const XpStoreJsonOps* doc = nullptr) {
  return xp_test_credential(action, id, i, f, fields, doc, copyServerRow);
}
struct OpdsServer {
  std::string name, url, username, password;
  struct Header {
    std::string name, value;
  };
  std::array<Header, 2> customHeaders;
};
struct OpdsTokens {
  std::string accessToken, refreshToken, refreshUrl;
};

template <class T, uint32_t Id>
struct CredentialFixture {
  static T& getInstance() {
    static T self;
    return self;
  }
  static bool saveToFile() { return perform(FixtureAction::Save, Id).len; }
  static bool fromJson(const XpStoreJsonOps& doc) {
    perform(FixtureAction::Read, Id, 0, 0, nullptr, &doc);
    return true;
  }
  static void toJson(const XpStoreJsonOps& doc) { perform(FixtureAction::Emit, Id, 0, 0, nullptr, &doc); }
  static size_t getCount() { return perform(FixtureAction::Count, Id).len; }
  static std::string_view field(size_t i, size_t f) {
    const auto b = perform(FixtureAction::Field, Id, i, f);
    return {reinterpret_cast<const char*>(b.data), b.len};
  }
  static size_t find(std::string_view key) {
    for (size_t i = 0; i < getCount(); ++i)
      if (field(i, 0) == key) return i;
    return SIZE_MAX;
  }
  static XpStoreBytes bytes(std::string_view s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
};
struct OpdsServerStore : CredentialFixture<OpdsServerStore, XP_STOREKIND_OPDS> {
  static const char* getFilePath() { return "/.crosspoint/opds.json"; }
  static bool loadFromFile() { return xp_servers_load(); }
  static void change(size_t i, const OpdsServer& s) {
    const auto& h = s.customHeaders;
    const XpStoreBytes args[]{bytes(s.name),    bytes(s.url),      bytes(s.username), bytes(s.password),
                              bytes(h[0].name), bytes(h[0].value), bytes(h[1].name),  bytes(h[1].value)};
    perform(FixtureAction::Change, XP_STOREKIND_OPDS, i, 0, args);
  }
  static bool addServer(const OpdsServer& s) {
    if (getCount() >= 8) {
      LOG_DBG("OPS", "Cannot add more servers, limit of %zu reached", size_t{8});
      return false;
    }
    change(SIZE_MAX, s);
    LOG_DBG("OPS", "Added server: %s", s.name.c_str());
    return saveToFile();
  }
  static bool updateServer(size_t i, const OpdsServer& s) {
    if (i >= getCount()) return false;
    change(i, s);
    LOG_DBG("OPS", "Updated server: %s", s.name.c_str());
    return saveToFile();
  }
  static bool removeServer(size_t i) {
    if (i >= getCount()) return false;
    LOG_DBG("OPS", "Removed server: %s", field(i, 0).data());
    perform(FixtureAction::Erase, XP_STOREKIND_OPDS, i);
    return saveToFile();
  }
};
struct OpdsTokenStore : CredentialFixture<OpdsTokenStore, XP_STOREKIND_TOKENS> {
  static const char* getFilePath() { return "/.crosspoint/opds_tokens.json"; }
  static bool loadFromFile() { return xp_tokens_load(); }
  static OpdsTokens get(const std::string& k) {
    auto b = bytes(k);
    auto i = perform(FixtureAction::Find, XP_STOREKIND_TOKENS, 0, 0, &b).len;
    if (i == SIZE_MAX) return {};
    return {std::string(field(i, 1)), std::string(field(i, 2)), std::string(field(i, 3))};
  }
  static bool put(const std::string& k, const OpdsTokens& t) {
    XpStoreBytes args[]{bytes(k), bytes(t.accessToken), bytes(t.refreshToken), bytes(t.refreshUrl)};
    return !perform(FixtureAction::Token, XP_STOREKIND_TOKENS, 0, 0, args).len || saveToFile();
  }
};
struct LcpPassphraseStore : CredentialFixture<LcpPassphraseStore, XP_STOREKIND_PASSPHRASES> {
  static const char* getFilePath() { return "/.crosspoint/lcp_passphrases.json"; }
  static bool loadFromFile() { return xp_passphrases_load(); }
  static std::string get(const std::string& k) {
    auto i = find(k);
    return i == SIZE_MAX ? std::string{} : std::string(field(i, 1));
  }
  static bool put(const std::string& k, const std::string& v) {
    auto i = find(k);
    if (v.empty()) {
      if (i == SIZE_MAX) return true;
      perform(FixtureAction::Erase, XP_STOREKIND_PASSPHRASES, i);
    } else {
      if (i != SIZE_MAX && field(i, 1) == v) return true;
      if (i == SIZE_MAX && getCount() >= 8) perform(FixtureAction::Erase, XP_STOREKIND_PASSPHRASES, 0);
      XpStoreBytes args[]{bytes(k), bytes(v)};
      perform(FixtureAction::Change, XP_STOREKIND_PASSPHRASES, i, 0, args);
    }
    return saveToFile();
  }
};
#define OPDS_STORE OpdsServerStore::getInstance()
#define OPDS_TOKENS OpdsTokenStore::getInstance()
#define LCP_PASSPHRASES LcpPassphraseStore::getInstance()
