// Native wrappers and fallback from 916724274 for the frozen sync models.
#include <ObfuscationUtils.h>
#include <PersistableStore.h>

#include <cstring>
#include <limits>

namespace obfuscation {
String obfuscateToBase64(std::string_view plaintext) {
  String encoded;
  if (!xp_store_encode(&encoded, {reinterpret_cast<const uint8_t*>(plaintext.data()), plaintext.size()})) return {};
  return encoded;
}

std::string deobfuscateFromBase64(const char* encoded, bool* ok) {
  return deobfuscateFromBase64(encoded, std::numeric_limits<size_t>::max(), ok, nullptr);
}

std::string deobfuscateFromBase64(const char* encoded, const size_t maxDecodedLength, bool* ok, bool* tooLong) {
  std::string result;
  const auto status = xp_store_decode(&result, nullptr, encoded, maxDecodedLength);
  if (ok) *ok = status == XP_DECODE_VALUE;
  if (tooLong) *tooLong = status == XP_DECODE_TOO_LONG;
  if (status != XP_DECODE_VALUE) return {};
  return result;
}

}  // namespace obfuscation

static unsigned xp_store_password_action(bool ok, bool tooLong, size_t length, size_t limit) {
  if (tooLong) return 0;
  if (ok) return 1;
  return length > limit ? 0 : 2;
}

std::string PersistableStoreBase::extractPassword(const XpStoreJsonOps& doc, bool& needsResave) {
  bool valid = false;
  return extractPassword(doc, needsResave, std::numeric_limits<size_t>::max(), valid);
}

std::string PersistableStoreBase::extractPassword(const XpStoreJsonOps& doc, bool& needsResave, const size_t maxLength,
                                                  bool& valid) {
  bool ok = false;
  bool tooLong = false;
  std::string pass = obfuscation::deobfuscateFromBase64(store_bridge::text(doc, store_bridge::rootKey("password_obf")),
                                                        maxLength, &ok, &tooLong);
  const char* legacyPassword = store_bridge::text(doc, store_bridge::rootKey("password"));
  const size_t legacyLength = strlen(legacyPassword);
  const auto action = xp_store_password_action(ok, tooLong, legacyLength, maxLength);
  valid = action != 0;
  if (!valid) return "";
  if (action == 2) {
    pass.assign(legacyPassword, legacyLength);
    if (!pass.empty()) needsResave = true;
  }
  return pass;
}
