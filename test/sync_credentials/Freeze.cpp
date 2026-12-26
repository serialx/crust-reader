#include <PersistableStore.h>

#define XP_KO_RECORD
struct PersistableStoreBase : PersistableStore<PersistableStoreBase> {};
#include <cassert>

#include "../../lib/KOReaderSync/KOReaderCredentialStore.cpp"
#include "Exercise.h"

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
