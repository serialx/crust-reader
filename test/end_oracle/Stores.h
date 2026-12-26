// JSON conversion and physical I/O are the boundaries covered by store_oracle.
// Run the real template and Rust transaction between these boundaries.
enum StoreId { State, Settings, Recent, Ko, Servers, Tokens, Lcp };
int writes;
struct StoreLock {
  StoreId id;
  bool locked = false;
  void lock() {
    if (locked) std::abort();
    locked = true;
    trace("lock", id);
  }
  void unlock() {
    if (!locked) std::abort();
    trace("unlock", id);
    locked = false;
  }
};
struct String {};
namespace store_bridge {
struct Input {
  XpStoreJsonOps ops{};
};
using Output = Input;
}  // namespace store_bridge
extern "C" bool xp_store_load(void*, uint32_t (*)(void*), bool (*)(void*), void (*)(void*));
#include "store.inc"

extern "C" bool test_read(const char* path) {
  const int id = *path - '0';
  trace("read", id, scenario.missing != id);
  if (scenario.missing == id) return false;
  trace("parse", id, scenario.invalid != id);
  return scenario.invalid != id;
}
#if SPLIT_LOAD
#include "locks.inc"
#else
bool PersistableStoreBase::readDocFromFile(const char* path, String&, store_bridge::Input&) { return test_read(path); }
#endif

bool PersistableStoreBase::writeDocToFile(const char* path, store_bridge::Output&) {
  const int id = *path - '0';
  bool ok = ++writes != scenario.failSave;
  trace("save", id, writes, ok);
  if (ok) scenario.upgrades &= ~(1 << id);
  return ok;
}

template <StoreId Id, class Derived = void>
struct Record : PersistableStore<std::conditional_t<std::is_void_v<Derived>, Record<Id, Derived>, Derived>> {
  Record() { this->storeMutex.id = Id; }
  static const char* getFilePath() {
    static constexpr char key[] = {char(48 + Id), 0};
    return key;
  }
  bool fromJson(const XpStoreJsonOps&) {
    trace("decode", Id);
    return true;
  }
  void toJson(const XpStoreJsonOps&) const { trace("encode", Id); }
};
bool migration(StoreId id) {
  bool upgrade = (scenario.upgrades >> id) & 1;
  trace("decode", id, upgrade);
  return upgrade;
}
namespace store_bridge {
bool load(int kind, const XpStoreJsonOps&, int, int) { return migration(kind == XP_STOREKIND_OPDS ? Servers : Tokens); }
}  // namespace store_bridge
#if SPLIT_LOAD
namespace ko {
struct File : Record<Ko, File> {
  using PersistableStoreBase::requestResave;
  bool migrate();
};
File& file() {
  static File instance;
  return instance;
}
const auto* path = File::getFilePath();
void init() { file(); }
void write(const XpStoreJsonOps& doc) { file().toJson(doc); }
void read(const XpStoreJsonOps& doc) {
  int model = 0, resave = 0, diagnostic = 0;
  auto xp_sync_store_load = [](auto...) { return migration(Ko); };
#include "sync.inc"
}
#include "sync_load.inc"
#include "sync_migrate.inc"
}  // namespace ko
#else
struct SyncRecord : Record<Ko, SyncRecord> {
  bool fromJson(const XpStoreJsonOps& doc) {
    int model = 0, resave = 0, diagnostic = 0;
    auto xp_sync_store_load = [](auto...) { return migration(Ko); };
#include "sync.inc"
  }
} KOREADER_STORE;
#endif
#if SPLIT_LOAD
static StoreLock credentialLocks[]{{Servers}, {Tokens}, {Lcp}};
extern "C" void xp_credential_lock(uint32_t kind, bool take) {
  auto& lock = credentialLocks[kind - XP_STOREKIND_OPDS];
  if (take)
    lock.lock();
  else
    lock.unlock();
}
extern "C" int test_migration(uint32_t kind) {
  auto id = credentialLocks[kind - XP_STOREKIND_OPDS].id;
  char key[]{char('0' + id), 0};
  if (!test_read(key)) return -1;
  if (id != Lcp) return migration(id);
  trace("decode", id);
  return 0;
}
extern "C" bool test_rewrite(uint32_t kind) {
  auto id = credentialLocks[kind - XP_STOREKIND_OPDS].id;
  char key[]{char('0' + id), 0};
  store_bridge::Output doc;
  trace("encode", id);
  return PersistableStoreBase::writeDocToFile(key, doc);
}
extern "C" void xp_servers_resave_failed() { LOG_ERR("PERSIST", "Failed to resave %s after format update", ""); }
#else
struct ServerRecord : Record<Servers, ServerRecord> {
  bool fromJson(const XpStoreJsonOps& doc) {
    int rows = 0, diagnostic = 0;
#include "servers.inc"
  }
} OPDS_STORE;
struct TokenRecord : Record<Tokens, TokenRecord> {
  bool fromJson(const XpStoreJsonOps& doc) {
    int rows = 0, diagnostic = 0;
#include "tokens.inc"
  }
} OPDS_TOKENS;
Record<Lcp> LCP_PASSPHRASES;
#endif
bool xp_recent_load() {
  bool ok = scenario.missing != Recent && scenario.invalid != Recent;
  trace("recents", ok);
  return ok;
}

// The three reads below are observable even when the final route is the same.
struct Field {
  const char* name;
  int value;
  operator int() const {
    trace(name, value);
    return value;
  }
  void operator=(int v) {
    value = v;
    trace(name, value, 1);
  }
  void operator++(int) {
    value = uint8_t(value + 1);
    trace("count.increment", value);
  }
};

// Arm only after initialization. Refuse real native string allocations, including
// the by-value copy at goToReader. Catch at the case boundary, never in setup.
int copyNumber;
bool tracking;
void* operator new(size_t n) {
  if (tracking) {
    const bool denied = ++copyNumber == scenario.refuse;
    trace(denied ? "new.refused" : "new", copyNumber, n);
    if (denied) throw std::bad_alloc();
  }
  if (auto* p = std::malloc(n ? n : 1)) return p;
  throw std::bad_alloc();
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, size_t) noexcept { std::free(p); }

struct Path {
  std::string bytes;
  Path() = default;
  Path(const Path& src) : bytes(src.bytes) { trace("path.copy", bytes.size()); }
  bool empty() const {
    trace("path.empty", bytes.empty());
    return bytes.empty();
  }
  void operator=(const char* path) {
    bytes = path;
    trace("path.assign", bytes.size());
  }
  operator std::string() const {
    trace("path.argument", bytes.size());
    return bytes;
  }
};

struct AppState : Record<State, AppState> {
  Path openEpubPath;
  Field readerActivityLoadCount{"count"}, showBootScreen{"show"}, lastSleepFromReader{"reader"};
  void toJson(const XpStoreJsonOps&) const {
    trace("state.encode", openEpubPath.bytes.size(), readerActivityLoadCount.value, showBootScreen.value);
  }
} APP_STATE;

struct CrossPointSettings : Record<Settings, CrossPointSettings> {
  enum SHORT_PWRBTN { SLEEP = 1, OTHER = 2 };
  enum { READER_MENU_TOOLBAR = 1, PWR_FRONTLIGHT = 10, IGNORE = 0 };
  Field readerMenuStyle{"style"}, doublePwrBtn{"double"}, shortPwrBtn{"short"};
  uint8_t pluginsEnabled = 0;
  int screenInverted = 1, frontlightOn = 1, frontlightRestoreOnWake = 1;
  int frontlightBrightness = 3, frontlightWarmth = 4, ble = 5, language = 0;
  const char* uiFontFamilyName = "";
  bool fromJson(const XpStoreJsonOps& doc) {
    auto xp_settings_read = [this](const XpStoreJsonOps*) {
      trace("settings.seed", readerMenuStyle.value);
      if (scenario.style != -1) readerMenuStyle = scenario.style;
      language = scenario.language;
      trace("settings.loaded", readerMenuStyle.value, language);
      return migration(Settings);
    };
#include "settings.inc"
  }
} SETTINGS;
