#include <PersistableStore.h>

#define XP_KO_RECORD
struct PersistableStoreBase : PersistableStore<PersistableStoreBase> {};
#include <cassert>

#include "../../lib/KOReaderSync/KOReaderCredentialStore.cpp"
#include "Exercise.h"

// The reference still uses the old facade. Lend its synthetic Base64
// implementation and native string slots to the shipping Rust codec.
extern "C" {
void xp_strings_drop(std::string* p, size_t n) {
  assert(n == 1);
  std::destroy_at(p);
}
void xp_strings_init(std::string* p, size_t n) {
  assert(n == 1);
  new (p) std::string;
}
void xp_strings_assign(std::string* p, size_t i, XpStoreBytes bytes) {
  assert(i == 0);
  p->assign(reinterpret_cast<const char*>(bytes.data), bytes.len);
}
uint8_t* xp_store_resize_text(std::string* text, size_t n) {
  text->resize(n);
  return reinterpret_cast<uint8_t*>(text->data());
}
bool xp_store_reserve(String* text, size_t n) {
  text->reserve(n);
  return true;
}
bool xp_store_append(String* text, const uint8_t* data, size_t n) {
  text->append(reinterpret_cast<const char*>(data), n);
  return true;
}
const uint8_t* xp_store_key() { return obfuscation::mac; }
int xp_store_encode_base64(uint8_t* dst, size_t cap, size_t* n, const uint8_t* src, size_t size) {
  auto value = base64::encode(src, size);
  *n = value.size();
  assert(cap > *n);
  memcpy(dst, value.data(), *n);
  return 0;
}
int xp_store_decode_base64(uint8_t* dst, size_t cap, size_t* n, const uint8_t* src, size_t size) {
  bool ok = false;
  assert(strlen(reinterpret_cast<const char*>(src)) == size);
  auto value = obfuscation::decode(reinterpret_cast<const char*>(src), &ok);
  assert(ok);
  *n = value.size();
  if (!dst) return -42;
  assert(cap >= *n);
  memcpy(dst, value.data(), *n);
  return 0;
}
}

Snapshot candidate(const std::string& input, const std::string& edit) {
  fake::resaves = 0;
  if (!wire_test::read(ko::path, input, [](auto& doc) {
        ko::read(doc);
        return true;
      }))
    std::abort();
  auto loaded = wire_test::write(ko::write);
  for (auto field :
       {XP_SYNC_STORE_USERNAME, XP_SYNC_STORE_PASSWORD, XP_SYNC_STORE_HEADER1_NAME, XP_SYNC_STORE_HEADER1_VALUE})
    ko::xp_ko_store_assign(field, 0, syncSpan(edit));
  return {loaded,
          wire_test::write(ko::write),
          ko::View::getMd5Password(),
          ko::View::getBasicAuthorization(),
          ko::View::getBaseUrl(),
          fake::resaves};
}

int main() {
  ko::init();
  for (int i = 0; i < 128; ++i) {
    const std::string sample(i % 47, char(65 + i % 26));
    JsonDocument doc;
    if (i % 5) doc["cfgVersion"] = i % 5;
    if (i & 1) doc["username"] = sample;
    if (i & 2)
      doc["password"] = sample;
    else
      doc["password_obf"] = obfuscation::obfuscateToBase64(sample);
    if (i & 4) doc["serverUrl"] = sample + "///";
    if (i & 8) doc["serverType"] = i % 4;
    if (i & 16) doc["syncBehavior"] = i % 3;
    if (i & 32) doc["matchMethod"] = i % 3;
    if (i & 64) {
      doc["sendMetadata"] = bool(i & 1);
      doc["syncClippings"] = bool(i & 2);
      doc["syncOnSleep"] = bool(i & 4);
    }
    for (int row = 0; row < i % 4; ++row) {
      doc["headers"][row]["name"] = sample;
      doc["headers"][row]["value_obf"] = obfuscation::obfuscateToBase64(sample);
    }
    std::string input;
    serializeJson(doc, input);
    auto edit = sample + std::string(1, '\0') + sample;
    auto expected = reference(input, edit);
    auto actual = candidate(input, edit);
    assert(actual == expected);
    ++expected.migrations;
    assert(!(actual == expected));
    --expected.migrations;
    for (auto* part : {&expected.loaded, &expected.edited, &expected.derived, &expected.basic, &expected.base}) {
      part->push_back('!');
      assert(!(actual == expected));
      part->pop_back();
    }
  }
}
