#include <DeviceSecret.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <StoreTestBoard.h>
#include <sys/wait.h>
#include <unistd.h>

#include <iostream>
#include <sstream>
#include <thread>

#include "CrossPointState.h"
#include "LcpPassphraseStore.h"
#include "OpdsServerStore.h"
#include "OpdsTokenStore.h"
#include "RecentBooksStore.h"
#include "WifiCredentialStore.h"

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
bool xp_test_opds_tokens_put(const XpStoreBytes*);
bool xp_test_lcp_passphrase_put(XpStoreBytes, XpStoreBytes);
bool oracle_identity(bool);
void oracle_identity_fields(void (*)(const uint8_t*, size_t));
}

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
    for (const auto& row : OPDS_STORE.getServers()) {
      fields.push_back(row.password);
      for (const auto& header : row.customHeaders) fields.push_back(header.value);
    }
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
  if (store == "state") return APP_STATE;
  if (store == "ko") return KOREADER_STORE;
  if (store == "opds") return OPDS_STORE;
  if (store == "tokens") return OPDS_TOKENS;
  if (store == "lcp") return LCP_PASSPHRASES;
  std::exit(2);
}
void probe() {
  // The writing thread is stopped inside print. A snapshot must finish
  // on the other thread before print returns. alarm bounds a deadlock.
  std::thread reader([] {
    auto& mutex = native().*Access::mutex();
    if (mutex.try_lock()) std::_Exit(3);
    if (store == "settings") (void)SETTINGS.statusBarSpec();
    if (store == "state") (void)APP_STATE.readerView();
    if (store == "opds") (void)OPDS_STORE.getServer(0);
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
  if (store == "device") return oracle_identity(load);
  std::exit(2);
}

// The mutation commands have fixed inputs so their allocation meters start
// after the command and arguments have been decoded.
const string key = "fixture", secret(48, 'q'), synthetic(64, 'a'), empty;
const OpdsServer server{"Test", "fixture", "user", secret, {{{"X-One", "1"}, {"X-Two", "2"}}}};
const OpdsTokens tokens{secret, "refresh", "endpoint"};
const OpdsTokens removed{};
string_view result(bool ok) { return ok ? "1" : "0"; }

string_view execute(string_view op) {
  if (store == "secret" && op == "get") {
    uint8_t data[32]{};
    bool ok = deviceSecret(data);
    fields.emplace_back(reinterpret_cast<char*>(data), sizeof(data));
    return result(ok);
  }
  if (op == "load" || op == "save") return result(persist(op == "load"));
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
  auto index = [&](string_view kind) -> size_t {
    return fault.starts_with(kind) ? std::stoul(fault.substr(kind.size())) : SIZE_MAX;
  };
  nativeCount = 0;
  nativeFail = index("cpp");
  String::attempts = 0;
  String::fail = static_cast<int>(index("str"));
  cssTestFailAllocation(index("rust"));
  card::meter = store != "secret" && !card::probe;
  auto status = execute(op);
  card::meter = false;
  if (!counts) {
    cssTestFailAllocation(SIZE_MAX);
    observe();
  }
  report(status);
}

void scenario(const string& line) {
  std::istringstream input(line);
  string board, primary, backup, op;
  if (!(input >> board >> store >> primary >> backup >> op)) std::exit(2);
  using namespace store_test;
  hasHome = board == "touch";
  if (!hasHome && board != "keys") std::exit(2);
  facts = bit(XP_SETTINGS_VECTOR_BUILD) | bit(XP_SETTINGS_FADING_FIX) | bit(XP_SETTINGS_LIGHT_BUILD) |
          bit(XP_SETTINGS_WARM_BUILD) | bit(XP_SETTINGS_HAPTIC_BUILD) | bit(XP_SETTINGS_SLIDE_BUILD) |
          bit(XP_SETTINGS_LIGHT);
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
    report("fatal-new");
    std::cout.flush();
    std::_Exit(0);
  }
  if (void* p = std::malloc(n ? n : 1)) return p;
  std::abort();
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, size_t) noexcept { std::free(p); }

int main(int argc, char** argv) {
  counts = argc == 2 && string_view(argv[1]) == "--counts";
  if (!counts && argc != 1) return 2;
  // The single-threaded parent never touches a singleton. Every scenario
  // starts with boot defaults, including cached device identity and mutexes.
  for (string line; std::getline(std::cin, line);) {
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
      std::cerr << "scenario failed, wait status " << status << '\n';
      return 1;
    }
  }
}
