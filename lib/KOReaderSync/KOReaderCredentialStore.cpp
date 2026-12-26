#if !defined(ARDUINO) && !defined(XP_KO_RECORD)
#include "../../test/sync_credentials/Legacy.cpp"
#else
#include <Logging.h>
#include <MD5Builder.h>
#include <ObfuscationUtils.h>
#include <PersistableStore.h>
#include <base64.h>

#include <cstdlib>

#include "KOReaderCredentialStore.h"
#include "SyncBridge.h"

namespace ko {
extern "C" AccountSlots* xp_ko_storage();
AccountSlots* binding;
namespace {
constexpr auto path = "/.crosspoint/koreader.json";

struct File : PersistableStoreBase {
  using PersistableStoreBase::extractPassword;
  using PersistableStoreBase::requestResave;
  bool migrate();
};
alignas(File) unsigned char lock[sizeof(File)];
File& file() { return *std::launder(reinterpret_cast<File*>(lock)); }
struct Context {
  std::string password, base;
  decltype(obfuscation::obfuscateToBase64(std::string{})) encoded;
};
XpSyncValue stringValue(const std::string& s) { return {0, 0, 0, syncSpan(s), 1}; }

std::string& slot(uint32_t field) {
  auto& t = text();
  if (field == XP_SYNC_STORE_USERNAME) return t.username;
  if (field == XP_SYNC_STORE_PASSWORD) return t.password;
  if (field == XP_SYNC_STORE_SERVER_URL) return t.serverUrl;
  auto& h = t.headers[(field - 8) / 2];
  return field & 1 ? h.value : h.name;
}

// Options have the same order as fields 3..7, followed by sleep.
uint8_t* option(uint32_t field) {
  if (field == XP_SYNC_STORE_SYNC_ON_SLEEP) return &binding->options[5];
  if (field < XP_SYNC_STORE_SERVER_TYPE || field > XP_SYNC_STORE_BEHAVIOR) return nullptr;
  return binding->options + (field - XP_SYNC_STORE_SERVER_TYPE);
}

extern "C" XpSyncValue xp_ko_store_read(void*, uint32_t field) {
  if (auto* n = option(field)) {
    const bool flag = field == XP_SYNC_STORE_SEND_METADATA || field == XP_SYNC_STORE_SYNC_CLIPPINGS ||
                      field == XP_SYNC_STORE_SYNC_ON_SLEEP;
    return {flag ? 2u : 1u, *n, 0, {nullptr, 0}, 1};
  }
  return stringValue(slot(field));
}
XpSyncValue get(void* raw, uint32_t field) {
  auto& c = *static_cast<Context*>(raw);
  if (field == XP_SYNC_STORE_EXTRACTED_PASSWORD) return stringValue(c.password);
  if (field == XP_SYNC_STORE_BASE_URL) {
    c.base = View::getBaseUrl();
    return stringValue(c.base);
  }
  return xp_ko_store_read(nullptr, field);
}
extern "C" void xp_ko_store_assign(uint32_t field, uint8_t value, XpSyncSpan bytes) {
  if (auto* n = option(field)) {
    *n = (field == XP_SYNC_STORE_SEND_METADATA || field == XP_SYNC_STORE_SYNC_CLIPPINGS ||
          field == XP_SYNC_STORE_SYNC_ON_SLEEP)
             ? uint8_t(value != 0)
             : value;
    if (field == XP_SYNC_STORE_MATCH_METHOD) LOG_DBG("KRS", "Set match method: %s", value ? "Binary" : "Filename");
    if (field == XP_SYNC_STORE_SEND_METADATA) LOG_DBG("KRS", "Set send metadata: %s", value ? "true" : "false");
    return;
  }
  slot(field).assign(reinterpret_cast<const char*>(bytes.data), bytes.len);
}
void loadField(void*, uint32_t field, XpSyncValue v) {
  const auto* bytes = reinterpret_cast<const char*>(v.text.data);
  if (field == XP_SYNC_STORE_SERVER_URL) {
    const std::string url(bytes, v.text.len);
    text().serverUrl = url;
    LOG_DBG("KRS", "Set server URL");
  } else if (field == XP_SYNC_STORE_HEADER0_VALUE || field == XP_SYNC_STORE_HEADER1_VALUE) {
    slot(field) = obfuscation::deobfuscateFromBase64(bytes);
  } else {
    xp_ko_store_assign(field, v.number, v.text);
    if (field == XP_SYNC_STORE_PASSWORD) LOG_DBG("KRS", "Set credentials");
    if (field == XP_SYNC_STORE_SERVER_TYPE) LOG_DBG("KRS", "Set server type: %u", static_cast<unsigned>(v.number));
    if (field == XP_SYNC_STORE_BEHAVIOR) LOG_DBG("KRS", "Set sync behavior: %s", v.number ? "Smart" : "Ask");
  }
}
void diagnostic(void*, uint32_t event, uint32_t value) {
  switch (static_cast<XpSyncStoreDiagnostic>(event)) {
    case XP_SYNC_STORE_DIAG_UNUSED:
      break;
    case XP_SYNC_STORE_DIAG_PIN_LEGACY:
      LOG_DBG("KRS", "Pre-v2 config used the old default server; pinning legacy server");
      break;
    case XP_SYNC_STORE_DIAG_BAD_SERVER_TYPE:
      LOG_DBG("KRS", "Invalid serverType %u in JSON, resetting to KOSYNC", value);
      break;
    case XP_SYNC_STORE_DIAG_BAD_MATCH_METHOD:
      LOG_DBG("KRS", "Invalid matchMethod %u in JSON, resetting to FILENAME", value);
      break;
    case XP_SYNC_STORE_DIAG_BAD_BEHAVIOR:
      LOG_DBG("KRS", "Invalid syncBehavior %u in JSON, resetting to ASK_EVERY_TIME", value);
      break;
  }
}

void write(const XpStoreJsonOps& doc) {
  Context context{};
  const XpSyncModel model{&context, xp_ko_store_read, [](void*, uint32_t, XpSyncValue) {}};
  xp_sync_store_save(&doc, &model, [](void* raw, XpSyncSpan plain) {
    auto& c = *static_cast<Context*>(raw);
    c.encoded = obfuscation::obfuscateToBase64(
        std::string_view(plain.len ? reinterpret_cast<const char*>(plain.data) : "", plain.len));
    if (plain.len && !c.encoded.length()) return XpSyncSpan{nullptr, SIZE_MAX};
    return XpSyncSpan{reinterpret_cast<const uint8_t*>(c.encoded.c_str()), c.encoded.length()};
  });
}

void read(const XpStoreJsonOps& doc) {
  bool resave = false;
  Context context{File::extractPassword(doc, resave), {}};
  const XpSyncModel model{&context, get, loadField};
  if (xp_sync_store_load(&doc, &model, resave, diagnostic)) {
    LOG_DBG("KRS", "Resaving KOReader credentials to update format");
    file().requestResave();
  }
}

void init() {
  ::new (lock) File();
  binding = ::new (xp_ko_storage()) AccountSlots;
  ::new (binding->slots) Text();
  std::atexit([] {
    text().~Text();
    file().~File();
  });
}

#ifndef XP_KO_RECORD
bool File::migrate() {
  std::lock_guard<std::mutex> guard(storeMutex);
  if (writeBlocked) return false;
  store_bridge::Output doc;
  write(doc.ops);
  return writeDocToFile(path, doc);
}
extern "C" void xp_ko_save_begin(void* slot, XpStoreSink* sink, XpStorePersistOps* ops) {
  file().beginReaderSave(path, slot, sink, ops);
}
extern "C" void xp_ko_save_end(void* slot, bool ok) {
  if (!ok) LOG_ERR("PERSIST", "Failed to write %s", path);
  PersistableStoreBase::endReaderSave(slot);
}
#endif
}  // namespace

#ifndef XP_KO_RECORD
void load() {
  init();
  XpStoreLoad input;
  XpStoreJsonOps doc;
  if (!xp_store_begin_load(&file(), path, &input, &doc)) return;
  read(doc);
  bool resave = false;
  xp_store_finish_load(&file(), &input, true, &resave);
  if (resave && !file().migrate()) LOG_ERR("PERSIST", "Failed to resave %s after format update", path);
}
#endif
std::string View::getMd5Password() {
  if (getPassword().empty()) {
    return "";
  }

  // Calculate MD5 hash of password using ESP32's MD5Builder
  MD5Builder md5;
  md5.begin();
  md5.add(getPassword().c_str());
  md5.calculate();

  return md5.toString().c_str();
}

std::string View::getBasicAuthorization() {
  const std::string credentials = getUsername() + ":" + getPassword();
  return std::string("Basic ") + base64::encode(credentials.c_str()).c_str();
}

std::string View::getBaseUrl() {
  uint8_t prefix = 0;
  const auto span = xp_sync_base_url(syncSpan(getServerUrl()), &prefix);
  std::string result = prefix ? "http://" : "";
  result.append(reinterpret_cast<const char*>(span.data), span.len);
  return result;
}

}  // namespace ko
#endif
