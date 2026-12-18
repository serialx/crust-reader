// Production parent callbacks and Rust policy. Script only the physical
// services and the children that normally run on later app frames.
#include <cassert>
#include <chrono>
#include <cstdio>
#include <functional>
#include <future>
#include <memory>
#include <mutex>
#include <string>
#include <variant>
#include <vector>

#include "CatalogNetwork.h"

using catalog::Command;
using catalog::Event;
#define LOG_ERR(...) ((void)0)
enum class StrId { STR_FETCH_FEED_FAILED, STR_DOWNLOAD_FAILED, STR_MEMORY_ERROR, STR_WIFI_CONN_FAILED };
const char* tr(int) { return "Search"; }
constexpr int STR_SEARCH = 1, WIFI_MODE_NULL = 0, WIFI_OFF = 0, WL_CONNECTED = 1;
std::string trace;
void expect(const std::string& expected) {
  if (trace != expected) fprintf(stderr, "expected [%s], got [%s]\n", expected.c_str(), trace.c_str());
  assert(trace == expected);
  trace.clear();
}

struct IPAddress {
  int address;
  IPAddress(int a, int, int, int) : address(a) {}
  bool operator==(const IPAddress&) const = default;
};
struct {
  bool on = false, joined = false;
  int ip = 0;
  int getMode() {
    trace += "mode ";
    return on;
  }
  int status() {
    trace += "status ";
    return joined;
  }
  IPAddress localIP() {
    trace += "ip ";
    return {ip, 0, 0, 0};
  }
  void disconnect(bool off) { trace += off ? "disconnect-off " : "disconnect "; }
  void mode(int value) {
    assert(value == WIFI_OFF);
    on = false;
    trace += "off ";
  }
} WiFi;
void delay(int ms) {
  assert(ms == 30);
  trace += "delay ";
}
void silentRestart() { trace += "restart "; }

struct WifiSelectionActivity {};
struct KeyboardEntryActivity {};
struct KeyboardResult {
  std::string text;
};
struct ActivityResult {
  bool isCancelled;
  std::variant<KeyboardResult> data;
};
bool oom = false;
template <class T>
std::unique_ptr<T> makeUniqueNoThrow(int, auto&, const char* title = nullptr, std::string initial = {}) {
  if (title) {
    assert(std::string(title) == "Search" && initial == "previous");
    trace += "keyboard ";
  } else
    trace += "picker ";
  return oom ? nullptr : std::make_unique<T>();
}

std::mutex panel;
bool rendering = false;
struct RenderLock {
  std::unique_lock<std::mutex> lock{panel};
  RenderLock() { rendering = true; }
  ~RenderLock() { rendering = false; }
};
struct FontCache {
  void releaseSdFontCaches() {
    assert(rendering);
    trace += "release ";
  }
};
struct Renderer {
  operator int() const { return 0; }
  FontCache cache;
  FontCache* getFontCacheManager() { return &cache; }
};
struct {
  unsigned free = 40000, block = 20000;
  unsigned getFreeHeap() {
    assert(!rendering);
    trace += "free ";
    return free;
  }
  unsigned getMaxAllocHeap() {
    assert(!rendering);
    trace += "block ";
    return block;
  }
} ESP;
struct HttpDownloader {
  enum DownloadError { OK, HTTP_ERROR, FILE_ERROR, ABORTED, UNAUTHORIZED, REQUEST_TOO_LARGE };
  struct Header {};
  static inline DownloadError response = OK;
  static int lastStatus() {
    trace += "status ";
    return 401;
  }
  static DownloadError postToFile(const std::string&, const std::string& body, const char* type, const std::string&,
                                  auto, bool*) {
    assert(!rendering && body == "request" && std::string(type) == "application/octet-stream");
    trace += "post ";
    return response;
  }
  static DownloadError downloadToFile(const std::string&, const std::string&, auto progress, bool* cancelled,
                                      const std::string&, const std::string&, const std::vector<Header>&, bool redirect,
                                      std::string*) {
    assert(!rendering && !redirect && !*cancelled);
    trace += "get ";
    progress(1, 100);
    if (!*cancelled) progress(2, 100);
    return *cancelled ? ABORTED : response;
  }
};
struct MappedInputManager {
  enum class Button { Back };
  bool back = false, home = false, touch = false;
  void update(bool transfer) {
    assert(transfer);
    trace += "poll ";
  }
  bool wasReleased(Button) { return back; }
  bool wasHomeGesture() { return home; }
};
struct Touch {
  bool touchReleased;
};
Touch touchSnapshotFrom(MappedInputManager& input) { return {input.touch}; }
unsigned millis() { return 10; }
struct ResourceLock {
  explicit ResourceLock(auto&) {}
};
struct ModelLock {
  explicit ModelLock(auto&) { assert(!rendering); }
};
struct RustActivityAdapter {
  void loop();
};
struct CatalogUiActivity : RustActivityAdapter {
  void onExit() { trace += "exit "; }
};
struct CatalogActivity : CatalogUiActivity {
  XpUiCatalogState ui{};
  XpUiSceneGate gate{};
  Renderer renderer;
  MappedInputManager mappedInput;
  std::function<void(const ActivityResult&)> callback;
  std::string statusMessage;
  size_t downloadProgress = 0, downloadTotal = 0;
  bool cancelDownload = false, goHomeAfterCancel = false;
  int lastDownloadStatus = 0;
  void frame(XpUiInput input, const XpUiCatalogHits* hits = nullptr) {
    auto effect = xp_ui_catalog_update(&ui, &gate, hits, &input, {1, 1, 0});
    catalogEffect(effect);
  }
  void requestUpdate(bool immediate = false) { trace += immediate ? "paint " : "update "; }
  void startActivityForResult(auto child, auto handler) {
    assert(child && xp_ui_catalog_awake(&ui));
    trace += "push ";
    callback = handler;
  }
  void finishChild(bool cancelled) {
    auto cb = std::move(callback);
    cb({cancelled, KeyboardResult{"refined"}});
  }
  std::string searchPrefill() {
    trace += "prefill ";
    return "previous";
  }
  void performSearch(const std::string& text) {
    assert(ui.mode == XP_UI_CATALOG_BROWSING);
    trace += text + " ";
  }
  void fail(StrId id, const std::string& detail = {}) {
    xp_ui_catalog_mode(&ui, XP_UI_CATALOG_ERROR);
    switch (id) {
      case StrId::STR_MEMORY_ERROR:
        trace += "oom ";
        break;
      case StrId::STR_WIFI_CONN_FAILED:
        trace += "join-failed ";
        break;
      case StrId::STR_FETCH_FEED_FAILED:
        trace += "large ";
        break;
      case StrId::STR_DOWNLOAD_FAILED:
        trace += "error " + detail;
        break;
    }
    requestUpdate();
  }
  virtual void startBrowse() { trace += "browse "; }
  virtual void downloadFinished(bool cancelled) { trace += cancelled ? "cancelled " : "done "; }
  void retryBrowse() { trace += "retry "; }
  void onGoHome() { trace += "home "; }
  void onExit();
  void checkAndConnectWifi(bool retry = false);
  Command transition(Event, bool = false);
  void launchWifiSelection();
  virtual void wifiSelectionCancelled();
  void launchSearch();
  void catalogEffect(const XpUiEffect&);
  void beginDownload(const std::string&);
  void onDownloadProgress(size_t, size_t);
  HttpDownloader::DownloadError downloadFile(const std::string&, const std::string&, const std::string&,
                                             const std::string&, const std::vector<HttpDownloader::Header>&,
                                             const std::string*, const char*, std::string* = nullptr);
  void finishDownload(HttpDownloader::DownloadError, const std::string& = {});
};
void RustActivityAdapter::loop() {
  XpUiCatalogHits hits{};
  hits.controls[0] = {{0, 0, 100, 100}, XP_UI_CATALOG_CANCEL_TRANSFER, 0, 1, 0};
  hits.control_count = 1;
  static_cast<CatalogActivity*>(this)->frame({.touch_x = 10, .touch_y = 10, .touch_flags = XP_UI_TOUCH_RELEASED},
                                             &hits);
}
struct OpdsBookBrowserActivity : CatalogActivity {
  std::string currentPath = "/search?q=stars&page=2";
  void releaseEntries() { trace += "release "; }
  void resetSelection() { trace += "reset "; }
  void beginLoading() { trace += "loading "; }
  void fetchFeed(const std::string& path) { trace += path; }
  void startBrowse() override;
  void downloadFinished(bool) override;
};
struct PluginHubInstallActivity : CatalogActivity {
  void wifiSelectionCancelled() override;
  void setResult(ActivityResult result) {
    assert(result.isCancelled);
    trace += "cancel ";
  }
  void finish() { trace += "pop "; }
};
// NETWORK_METHODS

void children(XpUiCatalogKind kind) {
  CatalogActivity a;
  xp_ui_catalog_init(&a.ui, kind, -1, 0);
  WiFi = {true, true, 1};
  a.checkAndConnectWifi();
  expect("status ip browse ");
  WiFi.ip = 0;
  a.checkAndConnectWifi();
  assert(a.ui.mode == XP_UI_CATALOG_WIFI_SELECTION);
  a.finishChild(true);
  expect("status ip picker update push join-failed update ");
  assert(!xp_ui_catalog_awake(&a.ui));
  WiFi.joined = false;
  a.frame({.released = XP_UI_CONFIRM});
  a.finishChild(false);
  expect("status picker update push browse ");
  xp_ui_catalog_mode(&a.ui, XP_UI_CATALOG_ERROR);
  WiFi = {true, true, 1};
  a.frame({.released = XP_UI_CONFIRM});
  expect("status ip retry ");
  WiFi.joined = false;
  oom = true;
  a.checkAndConnectWifi();
  expect("status picker oom update ");
  for (int i = 0; i < 3; i++) {
    oom = i == 2;
    xp_ui_catalog_mode(&a.ui, XP_UI_CATALOG_BROWSING);
    a.frame({.pressed = XP_UI_NAV_PREVIOUS});
    a.frame({.released = XP_UI_NAV_PREVIOUS});
    if (oom) {
      expect("prefill keyboard oom update ");
      break;
    }
    assert(a.ui.mode == XP_UI_CATALOG_SEARCH_INPUT);
    a.finishChild(i == 0);
    expect(i == 0 ? "prefill keyboard update push update " : "prefill keyboard update push refined ");
    assert(!xp_ui_catalog_awake(&a.ui));
  }
  oom = false;
  a.onExit();
  expect("exit mode disconnect delay restart ");
  WiFi.on = false;
  a.onExit();
  expect("exit mode ");
}

int main() {
  for (auto kind : {XP_UI_CATALOG_SERVERS, XP_UI_CATALOG_EDITOR}) {
    CatalogActivity local;
    xp_ui_catalog_init(&local.ui, kind, -1, 0);
    local.frame({.released = XP_UI_CONFIRM});
    expect("");
  }
  children(XP_UI_CATALOG_BROWSER);
  children(XP_UI_CATALOG_PLUGINS);
  PluginHubInstallActivity hub;
  xp_ui_catalog_init(&hub.ui, XP_UI_CATALOG_HUB, -1, 0);
  WiFi = {true, false, 0};
  hub.checkAndConnectWifi();
  hub.finishChild(true);
  hub.onExit();
  expect("status picker update push disconnect-off off cancel pop exit mode ");
  using Http = HttpDownloader;
  CatalogActivity a;
  xp_ui_catalog_init(&a.ui, XP_UI_CATALOG_HUB, -1, 0);
  auto transfer = [&](const std::string* body = nullptr) {
    a.beginDownload("book");
    assert(xp_ui_catalog_awake(&a.ui));
    return a.downloadFile("url", "dest", "", "", {}, body, nullptr);
  };
  ESP.free = 39999;
  assert(transfer() == Http::HTTP_ERROR);
  expect("paint release free ");
  ESP.free = 40000;
  ESP.block = 19999;
  assert(transfer() == Http::HTTP_ERROR);
  expect("paint release free block ");
  ESP.block = 20000;
  for (auto result : {Http::OK, Http::HTTP_ERROR, Http::UNAUTHORIZED, Http::FILE_ERROR, Http::REQUEST_TOO_LARGE}) {
    Http::response = result;
    assert(transfer() == result);
    const bool status = result == Http::HTTP_ERROR || result == Http::UNAUTHORIZED;
    assert(a.lastDownloadStatus == (status ? 401 : 0));
    assert(a.ui.progress == 2 && a.ui.total == 100);
    expect(std::string("paint release free block get poll paint poll ") + (status ? "status " : ""));
    a.finishDownload(result, "detail ");
    expect(result == Http::OK ? "done " : result == Http::REQUEST_TOO_LARGE ? "large update " : "error detail update ");
  }
  std::string body = "request";
  Http::response = Http::HTTP_ERROR;
  assert(transfer(&body) == Http::HTTP_ERROR && !a.lastDownloadStatus);
  expect("paint release free block post ");
  for (auto input : {MappedInputManager{true}, MappedInputManager{false, true}, MappedInputManager{false, false, true},
                     MappedInputManager{true, true}}) {
    a.mappedInput = input;
    assert(transfer() == Http::ABORTED);
    a.finishDownload(Http::ABORTED);
    expect(input.home ? "paint release free block get poll paint home "
                      : "paint release free block get poll paint cancelled ");
    a.cancelDownload = a.goHomeAfterCancel = false;
    std::unique_lock busy(panel);
    auto run = std::async(std::launch::async, [&] { a.onDownloadProgress(123, 456); });
    auto polled = run.wait_for(std::chrono::milliseconds(100)) == std::future_status::ready;
    busy.unlock();
    run.get();
    assert(polled && a.cancelDownload && a.goHomeAfterCancel == input.home);
    expect("poll paint ");
  }
  for (auto result : {Http::OK, Http::ABORTED, Http::HTTP_ERROR, Http::FILE_ERROR}) {
    OpdsBookBrowserActivity browser;
    browser.finishDownload(result);
    expect(result == Http::OK || result == Http::ABORTED ? "release reset loading /search?q=stars&page=2"
                                                         : "error update ");
  }
}
