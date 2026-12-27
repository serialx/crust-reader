#include <BoardConfig.h>
#include <CrossPointSettings.h>
#include <DeviceSecret.h>
#include <HalStorage.h>
#ifdef KO_LIFETIME
#include <probe/LiveSync.h>
#elif defined(STORE_LIVE)
#include "LiveSync.h"
#else
#include <KOReaderCredentialStore.h>
#endif
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include <xp_settings_table.h>

#include <iostream>
#include <sstream>
#include <thread>
#include <utility>

#include "CrossPointState.h"
#ifdef STORE_LIVE
#include "../support/CredentialStores.h"
#include "../support/RecentBooksStore.h"
#include "../support/WifiCredentialStore.h"
extern "C" bool oracle_locked(uint32_t);
#else
#include "LcpPassphraseStore.h"
#include "OpdsServerStore.h"
#include "OpdsTokenStore.h"
#include "RecentBooksStore.h"
#include "WifiCredentialStore.h"
#endif

extern "C" {
volatile uint64_t mbedtls_ct_zero = 0;
void cssTestFailAllocation(size_t);
size_t cssTestAllocationAttempts();
bool xp_test_settings_save();
void oracle_state_save();
void xp_test_ko_save();
bool xp_test_wifi_save();
bool xp_wifi_store_add(XpStoreBytes, XpStoreBytes);
bool xp_wifi_store_remove(XpStoreBytes);
bool xp_test_opds_reload();
bool xp_test_opds_put(size_t, const XpStoreBytes*);
bool xp_test_opds_remove(size_t);
using Visit = void (*)(void*, uint32_t, XpStoreBytes);
bool xp_test_opds_tokens_get(XpStoreBytes, void*, Visit);
bool xp_test_lcp_passphrase_get(XpStoreBytes, void*, Visit);
bool xp_test_opds_tokens_put(const XpStoreBytes*);
bool xp_test_lcp_passphrase_put(XpStoreBytes, XpStoreBytes);
enum class StoreProbe : uint8_t { SaveIdentity, LoadIdentity, EnsureIdentity, VisitServers };
uint8_t oracle_probe(StoreProbe);
void oracle_identity_fields(void (*)(const uint8_t*, size_t));
}

// Both synthetic settings profiles expose every compatible optional field.
uint8_t* xp_settings_record() { return &SETTINGS.vibration; }
#ifdef STORE_LIVE
XpSettingsProbes xp_settings_board() {
#else
uint32_t xp_settings_board() {
#endif
  auto bit = [](XpSettingsBoard flag) { return 1u << flag; };
  const auto bits = bit(XP_SETTINGS_VECTOR_BUILD) | bit(XP_SETTINGS_FADING_FIX) | bit(XP_SETTINGS_LIGHT_BUILD) |
                    bit(XP_SETTINGS_WARM_BUILD) | bit(XP_SETTINGS_HAPTIC_BUILD) | bit(XP_SETTINGS_SLIDE_BUILD) |
                    bit(XP_SETTINGS_LIGHT) | bit(XP_SETTINGS_DOUBLE_CLICK) | bit(XP_SETTINGS_COVER_GRID) |
                    bit(XP_SETTINGS_FRONT_KEYS) |
                    (store_test::hasHome ? bit(XP_SETTINGS_TOUCH) | bit(XP_SETTINGS_HOME_KEY) : 0);
#ifdef STORE_LIVE
  XpSettingsProbes probes{};
  for (unsigned i = 0; i <= XP_SETTINGS_CLOCK; ++i) probes.present[i] = (bits >> i) & 1;
  return probes;
#else
  return bits;
#endif
}
void xp_settings_plugins_begin(void* scratch, const char* const*, XpPluginLocationOps* ops) {
  *ops = {};
  ops->ctx = ::new (scratch) bool(false);
  ops->root = [](void*, size_t i) {
    card::Pause pause;
    return i == 1 && card::files.contains("/plugins/fixture/plugin.js");
  };
  ops->next = [](void* p) { return !std::exchange(*static_cast<bool*>(p), true); };
  ops->directory = [](void*) { return true; };
#ifdef STORE_LIVE
  ops->name = [](void*, char* name, size_t) -> size_t {
    std::copy_n("fixture", 8, name);
    return 7;
  };
  ops->marker = [](void*, const char* path) {
    card::Pause pause;
    return Storage.exists(path);
  };
  ops->append = [](void*, XpPluginSpan, XpPluginSpan, bool, bool, bool) {};
#else
  ops->name = [](void*) { return XpPluginSpan{reinterpret_cast<const uint8_t*>("fixture"), 7}; };
  ops->path = [](void*, size_t) {};
  ops->marker = [](void*, const char* tail) {
    card::Pause pause;
    return Storage.exists((std::string("/plugins/fixture") + tail).c_str());
  };
#endif
}
void xp_settings_plugins_end(void*) {}

#ifdef STORE_LIVE
extern "C" void oracle_reader_error() { LOG_ERR("PERSIST", "Failed to write %s", CrossPointState::getFilePath()); }
#endif

#ifdef KO_LIFETIME
#define RUN_SCENARIO runLive
#define STORE_CALLS <Calls.inc>
#include "ko/Scenario.inc"
#else
namespace {
using namespace std::literals;
using std::string;
using std::string_view;
using wifi_store::bytes;

size_t nativeCount, nativeFail = SIZE_MAX;
string store;
std::vector<string> fields;
bool counts;

string unhex(string_view s) {
  string result;
  constexpr auto alphabet = "0123456789abcdef"sv;
  if (s.size() % 2) std::exit(2);
  for (size_t i = 0; i < s.size(); i += 2) {
    auto a = alphabet.find(s[i]), b = alphabet.find(s[i + 1]);
    if (a == alphabet.npos || b == alphabet.npos) std::exit(2);
    result += static_cast<char>(16 * a + b);
  }
  return result;
}

void hex(string_view s) {
  constexpr auto digits = "0123456789abcdef";
  for (unsigned char ch : s) std::cout << digits[ch / 16] << digits[ch % 16];
}

void report(string_view result) {
  card::meter = false;
  ordered::finish();
  if (counts) {
    std::cout << String::attempts << ' ' << cssTestAllocationAttempts() << ' ' << nativeCount << '\n';
    return;
  }
  std::cout << result;
  for (const auto& op : card::trace) std::cout << "\tio " << op;
  for (const auto& [path, data] : card::files) {
    std::cout << "\tfile " << path << ' ';
    hex(data);
  }
  for (const auto& line : store_test::logs) {
    std::cout << "\tlog ";
    hex(line);
  }
  for (const auto& value : fields) {
    std::cout << "\tfield ";
    hex(value);
  }
  std::cout << '\n';
}

const char* path() {
  if (store == "settings") return SETTINGS.getFilePath();
  if (store == "state") return APP_STATE.getFilePath();
  if (store == "ko") return KOREADER_STORE.getFilePath();
  if (store == "wifi") return wifi_store::path;
  if (store == "recent") return recent_books::PATH;
  if (store == "opds") return OPDS_STORE.getFilePath();
  if (store == "tokens") return OPDS_TOKENS.getFilePath();
  if (store == "lcp") return LCP_PASSPHRASES.getFilePath();
  if (store == "device") return "/.crosspoint/lcp_device.json";
  if (store == "secret") return "devid/secret";
  std::exit(2);
}

// Only observe synthetic credentials. Re-encoding a wrong-key decode alone
// would give the original ciphertext, hiding the changed in-memory value.
void observe() {
  if (store == "device") {
    oracle_identity_fields(
        [](const uint8_t* p, size_t n) { fields.emplace_back(reinterpret_cast<const char*>(p), n); });
  } else if (store == "wifi") {
    fields.push_back(wifi_store::getLastConnectedSsid());
    for (size_t i = 0; auto row = wifi_store::getCredentialAt(i); ++i) {
      fields.push_back(row->ssid);
      fields.push_back(row->password);
    }
  } else if (store == "ko") {
    fields.push_back(KOREADER_STORE.getPassword());
    for (const auto& header : KOREADER_STORE.getCustomHeaders()) fields.push_back(header.value);
  } else if (store == "opds") {
#ifdef STORE_LIVE
    for (size_t i = 0; i < xp_servers_count(); ++i) {
      for (auto f : {3, 5, 7}) fields.emplace_back(OPDS_STORE.field(i, f));
    }
#else
    for (const auto& row : OPDS_STORE.getServers()) {
      fields.push_back(row.password);
      for (const auto& header : row.customHeaders) fields.push_back(header.value);
    }
#endif
  } else if (store == "tokens") {
    auto t = OPDS_TOKENS.get("fixture");
    fields = {t.accessToken, t.refreshToken, t.refreshUrl};
  } else if (store == "lcp") {
    fields.push_back(LCP_PASSPHRASES.get("fixture"));
  }
}

struct Access : PersistableStoreBase {
  static auto mutex() { return &Access::storeMutex; }
};
PersistableStoreBase& native() {
  if (store == "settings") return SETTINGS;
#ifdef STORE_LIVE
  if (store == "state") return *xp_state_file();
#else
  if (store == "state") return APP_STATE;
#endif
  if (store == "ko") return KOREADER_STORE;
#ifndef STORE_LIVE
  if (store == "opds") return OPDS_STORE;
  if (store == "tokens") return OPDS_TOKENS;
  if (store == "lcp") return LCP_PASSPHRASES;
#endif
  std::exit(2);
}
void probe() {
  // The file thread is stopped in the SDK. A snapshot must finish
  // on the other thread before I/O resumes. alarm bounds a deadlock.
  std::thread reader([] {
#ifdef STORE_LIVE
    if (store == "opds" || store == "tokens" || store == "lcp") {
      if (!oracle_locked(store == "opds"     ? XP_STOREKIND_OPDS
                         : store == "tokens" ? XP_STOREKIND_TOKENS
                                             : XP_STOREKIND_PASSPHRASES))
        std::_Exit(3);
      observe();
      return;
    }
#else
    if (store == "opds") (void)OPDS_STORE.getServer(0);
#endif
    auto& mutex = native().*Access::mutex();
    if (mutex.try_lock()) std::_Exit(3);
    if (store == "settings") (void)SETTINGS.statusBarSpec();
    if (store == "state") fields.push_back(APP_STATE.openEpubPath);
    observe();
  });
  reader.join();
  fields.clear();
  card::event("locked", path(), 0);
}

bool persist(bool load) {
  if (store == "settings") return load ? SETTINGS.loadFromFile() : SETTINGS.saveToFile();
  if (store == "state") return load ? APP_STATE.loadFromFile() : APP_STATE.saveToFile();
  if (store == "ko") return load ? KOREADER_STORE.loadFromFile() : KOREADER_STORE.saveToFile();
  if (store == "wifi") return load ? xp_wifi_store_load() : xp_test_wifi_save();
  if (store == "recent") return load ? xp_recent_load() : xp_recent_save();
  if (store == "opds") return load ? OPDS_STORE.loadFromFile() : OPDS_STORE.saveToFile();
  if (store == "tokens") return load ? OPDS_TOKENS.loadFromFile() : OPDS_TOKENS.saveToFile();
  if (store == "lcp") return load ? LCP_PASSPHRASES.loadFromFile() : LCP_PASSPHRASES.saveToFile();
  if (store == "device") return oracle_probe(load ? StoreProbe::LoadIdentity : StoreProbe::SaveIdentity) != 0;
  std::exit(2);
}

// The mutation commands have fixed inputs so their allocation meters start
// after the command and arguments have been decoded.
const string key = "fixture", secret(48, 'q'), synthetic(64, 'a'), empty;
const OpdsServer server{"Test", "fixture", "user", secret, {{{"X-One", "1"}, {"X-Two", "2"}}}};
const OpdsTokens tokens{secret, "refresh", "endpoint"};
const OpdsTokens removed{};
string_view result(bool ok) { return ok ? "1" : "0"; }

#ifdef STORE_LIVE
string_view execute(string_view op);
#include "Joint.h"
#include "Rows.h"
#include "State.h"
#endif

string_view execute(string_view op) {
  if (store == "secret" && op == "get") {
    uint8_t data[32];
    memset(data, 0x19, sizeof(data));
    bool ok = deviceSecret(data);
    fields.emplace_back(reinterpret_cast<char*>(data), sizeof(data));
    return result(ok);
  }
#ifdef STORE_LIVE
  if (ordered::stateCase && (op == "reader" || op == "change" || op == "clear")) return stateAction(op);
  if (ordered::rowCase && op != "load" && op != "save" && op != "put" && op != "erase") return readRows(op);
  if (op == "blocked") return blocked();
  if (op == "ensure" && store == "device") return oracle_probe(StoreProbe::EnsureIdentity) == 1 ? "1" : "memory";
  if ((op == "reload" && store == "opds") || (op == "load" && store == "device")) {
    auto status = oracle_probe(op == "reload" ? StoreProbe::VisitServers : StoreProbe::LoadIdentity);
    return status == 2 ? "memory" : result(status != 0);
  }
#endif
  if (op == "load" || op == "save") return result(persist(op == "load"));
  if (store == "settings" && op == "pair") {
    // Two distinct writes in one fixture, in settings_store/Save.cpp order.
    bool first = KOREADER_STORE.saveToFile();
    bool second = SETTINGS.saveToFile();
    return first ? (second ? "11" : "10") : (second ? "01" : "00");
  }
  if (op == "browser-get") {
    auto visit = +[](void*, uint32_t, XpStoreBytes b) {
      card::Pause pause;
      fields.emplace_back(reinterpret_cast<const char*>(b.data), b.len);
    };
    if (store == "tokens") return result(xp_test_opds_tokens_get(bytes(key), nullptr, visit));
    if (store == "lcp") return result(xp_test_lcp_passphrase_get(bytes(key), nullptr, visit));
    std::exit(2);
  }
  if (op == "owner") {
    if (store == "settings") return result(xp_test_settings_save());
    if (store == "state") {
      oracle_state_save();
      return "void";
    }
    if (store == "ko") {
      xp_test_ko_save();
      return "void";
    }
  }
  if (op == "reload" && store == "opds") return result(xp_test_opds_reload());
  bool browser = op.starts_with("browser-");
  if (browser) op.remove_prefix(8);
  bool erase = op == "erase";
  if (op != "put" && op != "update" && !erase) std::exit(2);
  if (op == "update" && store != "opds") std::exit(2);
  if (browser && store != "opds" && store != "tokens" && store != "lcp") std::exit(2);
  if (store == "tokens") {
    const auto& row = erase ? removed : tokens;
    XpStoreBytes args[]{bytes(key), bytes(row.accessToken), bytes(row.refreshToken), bytes(row.refreshUrl)};
    return result(browser ? xp_test_opds_tokens_put(args) : OPDS_TOKENS.put(key, row));
  }
  if (store == "lcp") {
    const auto& value = erase ? empty : synthetic;
    return result(browser ? xp_test_lcp_passphrase_put(bytes(key), bytes(value)) : LCP_PASSPHRASES.put(key, value));
  }
  if (store == "opds") {
    if (erase) return result(browser ? xp_test_opds_remove(0) : OPDS_STORE.removeServer(0));
    if (!browser) return result(op == "put" ? OPDS_STORE.addServer(server) : OPDS_STORE.updateServer(0, server));
    XpStoreBytes args[]{bytes(server.name), bytes(key), bytes(server.username), bytes(secret),
                        bytes("X-One"),     bytes("1"), bytes("X-Two"),         bytes("2")};
    return result(xp_test_opds_put(op == "put" ? SIZE_MAX : 0, args));
  }
  if (store == "wifi")
    return result(erase ? xp_wifi_store_remove(bytes(key)) : xp_wifi_store_add(bytes(key), bytes(secret)));
  if (store == "recent") {
    if (erase) return result(recent_books::removeByPath(key));
    recent_books::addBook(key, "title", "author", "cover");
    return "void";
  }
  if (store == "ko" && erase) {
    KOREADER_STORE.clearCredentials();
    return "void";
  }
  std::exit(2);
}

void command(const string& token) {
  auto at = token.find('@');
  auto op = token.substr(0, at);
  auto& fault = card::fault;
  fault = at == string::npos ? "" : token.substr(at + 1);
  card::trace.clear();
  card::renameCount = 0;
  card::probe = fault == "lock" ? probe : nullptr;
  fields.clear();
  store_test::logs.clear();
  // The row sweep can refuse an allocation on an already failing I/O path.
  auto allocation = fault;
#ifdef STORE_LIVE
  if (ordered::rowCase || ordered::stateCase) {
    if (const auto split = fault.find('@'); split != string::npos) {
      allocation = fault.substr(split + 1);
      fault.resize(split);
    }
  }
#endif
  auto index = [&](string_view kind) -> size_t {
    return allocation.starts_with(kind) ? std::stoul(allocation.substr(kind.size())) : SIZE_MAX;
  };
  nativeCount = 0;
  nativeFail = index("cpp");
  String::attempts = 0;
  String::fail = static_cast<int>(index("str"));
  auto rustFail = index("rust");
  cssTestFailAllocation(rustFail);
  card::meter = store != "secret" && !card::probe;
  ordered::begin();
  auto status = execute(op);
#ifdef STORE_LIVE
  if (ordered::rowCase) {
    // Keep this observer's own count lock out of the product transcript.
    const bool active = std::exchange(ordered::active, false);
    const auto count = store == "recent" ? recent_books::count() : xp_wifi_store_count();
    ordered::active = active;
    ordered::emit(ordered::Snapshot, count, status == "1");
  }
#endif
  ordered::finish();
  card::meter = false;
  if (nativeFail != SIZE_MAX || (rustFail != SIZE_MAX && cssTestAllocationAttempts() <= rustFail) ||
      (String::fail >= 0 && String::attempts <= String::fail)) {
    std::cerr << "allocation refusal not reached: " << token << '\n';
    std::_Exit(5);
  }
  if (!counts) {
    cssTestFailAllocation(SIZE_MAX);
    if (op != "browser-get") observe();
#ifdef STORE_LIVE
    if (ordered::stateCase) observeState();
    if (ordered::rowCase && store == "recent") {
      for (size_t i = 0; auto book = recent_books::at(i); ++i) {
        for (auto field : {book->path, book->title, book->author, book->coverBmpPath}) fields.emplace_back(field);
      }
    }
#endif
  }
  report(status);
}

void scenario(const string& line) {
  std::istringstream input(line);
  string board, primary, backup, op;
  if (!(input >> board >> store >> primary >> backup >> op)) std::exit(2);
#ifdef STORE_LIVE
  if (board == "state") {
    if (!ordered::stream || !privatePipe() || store != "state") std::exit(2);
    ordered::stateCase = true;
    board = "keys";
  }
  if (board == "rows") {
    prepareRows(backup);
    board = "keys";
    backup = "-";
  }
  if (store == "joint") return joint(input, primary, backup, op);
#endif
  store_test::hasHome = board == "touch";
  if (board == "plugin")
    card::files["/plugins/fixture/plugin.js"] = "";
  else if (!store_test::hasHome && board != "keys")
    std::exit(2);
  if (primary != "-") card::files[path()] = unhex(primary == "_" ? "" : primary);
  if (backup != "-") card::files[string(path()) + ".bak"] = unhex(backup);
  do {
    command(op);
  } while (input >> op);
}
}  // namespace

// No throwing across the Rust ABI. A refused infallible allocation is a
// terminal outcome. Capture the card exactly where allocation stopped.
void* operator new(size_t n) {
  if (card::meter && nativeCount++ == nativeFail) {
#ifdef STORE_LIVE
    ordered::allocated(ordered::New, nativeCount - 1, n, nullptr);
#endif
    report("fatal-new");
    std::cout.flush();
    std::_Exit(0);
  }
  if (void* p = std::malloc(n ? n : 1)) {
#ifdef STORE_LIVE
    if (card::meter) ordered::allocated(ordered::New, nativeCount - 1, n, p);
#endif
    return p;
  }
  std::abort();
}
void operator delete(void* p) noexcept {
#ifdef STORE_LIVE
  ordered::released(ordered::Delete, p);
#endif
  std::free(p);
}
void operator delete(void* p, size_t) noexcept { ::operator delete(p); }

int main(int argc, char** argv) {
  counts = argc == 2 && string_view(argv[1]) == "--counts";
#ifdef STORE_LIVE
  ordered::leaves = argc == 3 && string_view(argv[1]) == "--leaves";
  if (ordered::leaves && !privatePipe()) return 2;
  if (argc == 3 && (ordered::leaves || string_view(argv[1]) == "--trace")) {
    ordered::stream = fopen(argv[2], "wb");
    if (!ordered::stream) return 2;
  } else
#endif
      if (!counts && argc != 1)
    return 2;
  // The single-threaded parent never touches a singleton. Every scenario
  // starts with boot defaults, including cached device identity and mutexes.
  size_t number = 0;
  for (string line; std::getline(std::cin, line);) {
    ++number;
    auto pid = fork();
    if (pid < 0) return 4;
    if (!pid) {
      alarm(10);
      scenario(line);
      std::cout.flush();
      std::_Exit(0);
    }
    int status;
    if (waitpid(pid, &status, 0) != pid || status) {
      std::cerr << "scenario " << number << " failed, wait status " << status << '\n';
      return 1;
    }
  }
}
#endif
