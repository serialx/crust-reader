// Keep these private store objects distinct from the firmware class in the drawing units.
#define PersistableStoreBase HostStore
// Native owners used by the shipping persistence entry points during cold setup.
#include <KOReaderCredentialStore.h>
#include <xp_settings.h>
#undef PersistableStoreBase

#include <algorithm>
#include <atomic>
#include <mutex>
#include <utility>

#include "boot.h"

struct HostStore {
  std::mutex mutex;
  bool resave = false;
};

namespace {
struct State {
  uint32_t cycles[4]{};
  uint8_t count{};
  bool fromReader{}, boot = true;
  std::string path;
};
static_assert(offsetof(State, path) == 24);
State state;
HostStore stateFile, settingsFile, syncFile;
std::mutex recent, credentials[3];
XpPluginSubscriber subscribers[XP_PLUGIN_MAX_EVENT_PLUGINS]{};
constexpr auto settingsPath = "/.crosspoint/settings.json";
bool append(void* ctx, const uint8_t* bytes, size_t n) {
  call("store.append");
  if (n) static_cast<std::string*>(ctx)->append(reinterpret_cast<const char*>(bytes), n);
  return true;
}
}  // namespace

bool board[XP_SETTINGS_CLOCK + 1];

extern "C" {
std::atomic<size_t> XP_SERVER_LEN{};
bool xp_state_persist(const XpStoreJsonOps*);
void xp_settings_apply_timezone();
bool xp_recent_load();

void xp_store_acquire(HostStore* store) {
  call(__func__);
  store->mutex.lock();
  store->resave = false;
}
bool xp_store_release(HostStore* store, bool) {
  call(__func__);
  const bool requested = std::exchange(store->resave, false);
  store->mutex.unlock();
  return requested;
}
State* xp_state_record() {
  call(__func__);
  return &state;
}
void xp_strings_assign(std::string* text, size_t i, XpStoreBytes b) {
  call(__func__);
  if (i || text != &state.path) unserved("xp_strings_assign");
  if (b.len)
    text->assign(reinterpret_cast<const char*>(b.data), b.len);
  else
    text->clear();
}
uint8_t* xp_settings_record() {
  call(__func__);
  return settings;
}
XpSettingsProbes xp_settings_board() {
  call(__func__);
  XpSettingsProbes probes{};
  std::copy_n(board, std::size(board), probes.present);
  return probes;
}
void xp_settings_set_timezone(const char* rule) {
  call(__func__);
  check(setenv("TZ", rule && *rule ? rule : "UTC0", 1) == 0, "time zone");
  tzset();
}
void xp_recent_mutex(bool take) {
  call(__func__);
  if (take)
    recent.lock();
  else
    recent.unlock();
}
void xp_credential_lock(uint32_t kind, bool take) {
  call(__func__);
  if (kind < XP_STOREKIND_OPDS || kind > XP_STOREKIND_PASSPHRASES) unserved("xp_credential_lock");
  auto& lock = credentials[kind - XP_STOREKIND_OPDS];
  if (take)
    lock.lock();
  else
    lock.unlock();
}
const XpPluginSubscriber* xp_event_table() {
  call(__func__);
  return subscribers;
}
}

void loadDocuments() {
  XpStoreLoad input;
  XpStoreJsonOps doc;
  bool resave = false;
  call("xp_store_begin_load");
  if (xp_store_begin_load(&stateFile, "/.crosspoint/state.json", &input, &doc)) {
    call("xp_state_persist");
    const bool ok = xp_state_persist(&doc);
    call("xp_store_finish_load");
    check(xp_store_finish_load(&stateFile, &input, ok, &resave) && !resave, "load state");
  }
  if (!state.boot) unserved("splashless wake");

  call("xp_store_begin_load");
  if (xp_store_begin_load(&settingsFile, settingsPath, &input, &doc)) {
    call("xp_settings_read");
    settingsFile.resave = xp_settings_read(&doc);
    call("xp_store_finish_load");
    check(xp_store_finish_load(&settingsFile, &input, true, &resave), "load settings");
    if (resave) {
      std::lock_guard lock(settingsFile.mutex);
      XpStoreOutputStorage storage;
      std::string bytes;
      call("xp_store_output");
      xp_store_output(&storage, &bytes, append, &doc);
      call("xp_settings_write");
      xp_settings_write(&doc, [](void* ctx, size_t n) {
        call("store.append");
        auto& out = *static_cast<std::string*>(ctx);
        const auto offset = out.size();
        out.resize(offset + n);
        return reinterpret_cast<uint8_t*>(out.data() + offset);
      });
      call("xp_store_write_document");
      if (!xp_store_write_document(settingsPath, &bytes, &doc))
        std::puts("log Failed to resave /.crosspoint/settings.json after format update");
    }
  } else {
    std::puts("settings defaults");
  }
  call("xp_settings_apply_timezone");
  xp_settings_apply_timezone();
  call("xp_recent_load");
  xp_recent_load();
  call("xp_i18n_select_language");
  selectLanguage();
  call("xp_ko_storage");
  auto* account = new (ko::xp_ko_storage()) ko::AccountSlots;
  new (account->slots) ko::Text();
  call("xp_store_begin_load");
  if (xp_store_begin_load(&syncFile, "/.crosspoint/koreader.json", &input, &doc)) unserved("ko::read");
  call("xp_servers_load");
  xp_servers_load();
  call("xp_tokens_load");
  xp_tokens_load();
  call("xp_passphrases_load");
  xp_passphrases_load();
  // Match fault.py's breakpoint at UITheme::reload, after load and any resave.
  if (sample.injectGrid) {
    check(settings[Field::uiTheme] != 4, "Grid survived X3 load");
    settings[Field::uiTheme] = 4;
    std::puts("injected Grid before reload");
  }
  reloadTheme();
  call("xp_plugin_refresh");
  xp_plugin_refresh(settings[Field::pluginsEnabled] != 0);
}
extern "C" size_t xp_servers_count() { return XP_SERVER_LEN.load(std::memory_order_relaxed); }
