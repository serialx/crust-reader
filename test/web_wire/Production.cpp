// The same app as in firmware with scripted HAL sockets, files and device facts.
#include <lib/KOReaderSync/KOReaderStorage.h>
#include <xp_http_transfer.h>
#include <xp_web_physical.h>

#include <cstdio>
#include <sstream>
#include <vector>

#include "Fixtures.inc"
#include "lib/hal/HalWebSocket.h"

struct Pipe {
  std::string in, out;
  bool accepted = false, closed = false;
  size_t at = 0;
};
static Pipe pipes[4];
// Separate connections to one server, so an interrupted queue dies with the session.
static std::vector<std::string> requests;
static size_t nextRequest;
static std::string replies;
static size_t quota, splitAt;
static std::string discoveryReply;
static bool abortInput;
static size_t live;
static HalFile& file(XpSdFileSlot* slot) { return *reinterpret_cast<HalFile*>(slot->words[0]); }
extern "C" {
bool xp_test_web_pumps(size_t count);
void digest(const uint8_t*, size_t, const uint8_t*, size_t, uint8_t*);
void xp_native_sd_handle_init(XpSdFileSlot* slot) {
  slot->words[0] = reinterpret_cast<uintptr_t>(new HalFile);
  ++live;
}
void xp_native_sd_handle_destroy(XpSdFileSlot* slot) {
  delete &file(slot);
  --live;
}
int32_t xp_native_sd_file_read(XpSdFileSlot* slot, uint8_t* bytes, size_t n) { return file(slot).read(bytes, n); }
void xp_web_clear_cache(const char*, const char*, bool) { std::abort(); }
void xp_web_sleep_image_changed(const char* p) { sleepImageChanged(p); }
bool xp_test_cancel() { return host::cancelled; }
bool xp_test_clip(const uint8_t*, size_t) { return true; }
void xp_test_dirty() { host::trace.emplace_back("dirty"); }
const char* xp_test_label(uint16_t id) {
#ifdef XP_WEB_LOOPBACK
  if (id == XP_MEMORY_LABEL) return tr(STR_MEMORY_ERROR);
#endif
  return I18N.get(static_cast<StrId>(id));
}
const XpHttpLeaves* xp_test_web_http() {
  static const XpHttpRadioLeaves radio{[](int32_t* mode) {
                                         *mode = 1;
                                         return 0;
                                       },
                                       [](int32_t mode) {
                                         host::trace.emplace_back(mode ? "power-save-release" : "power-save-acquire");
                                         return 0;
                                       }};
  static const XpHttpLeaves leaves{nullptr, nullptr, &radio, nullptr, nullptr};
  return &leaves;
}
#ifndef XP_WEB_LOOPBACK
int hal_web_listen(uint16_t port) { return port; }
int hal_web_accept(int listener, bool noDelay) {
  if (listener == 80 && pipes[0].closed && nextRequest < requests.size()) {
    replies += pipes[0].out;
    pipes[0] = {requests[nextRequest++]};
  }
  assert(noDelay == (listener == 80));
  for (int fd = listener == 80 ? 0 : 1; fd < (listener == 80 ? 1 : 4); ++fd) {
    auto& p = pipes[fd];
    if (!p.in.empty() && !p.accepted) {
      p.accepted = true;
      return fd;
    }
  }
  return -2;
}
int hal_web_no_delay(int, bool) { return 0; }
int hal_web_connected(int fd) {
  auto& p = pipes[fd];
  return !p.closed && (!abortInput || p.at < splitAt);
}
int hal_web_available(int fd) {
  auto& p = pipes[fd];
  return hal_web_connected(fd) ? (p.at < splitAt ? std::min(p.in.size(), splitAt) : p.in.size()) - p.at : 0;
}
int hal_web_readable(int fd, uint32_t) { return hal_web_available(fd) > 0; }
int hal_web_receive(int fd, uint8_t* data, size_t size, uint32_t) {
  auto& p = pipes[fd];
  auto n = std::min(size, static_cast<size_t>(hal_web_available(fd)));
  if (!n) return hal_web_connected(fd) ? -2 : -3;
  memcpy(data, p.in.data() + p.at, n);
  p.at += n;
  return n;
}
int hal_web_send(int fd, const uint8_t* data, size_t n, uint32_t) {
  auto& p = pipes[fd];
  if (p.out.size() >= quota) {
    p.closed = true;
    return -3;
  }
  n = std::min(n, quota - p.out.size());
  p.out.append(reinterpret_cast<const char*>(data), n);
  return n;
}
int hal_web_udp(uint16_t p) {
  assert(p == 8134);
  return p;
}
int hal_web_receive_from(int, uint8_t* data, size_t n, HalWebPeer* peer) {
  if (!discoveryReply.empty()) return -2;
  assert(n >= 5);
  *peer = {0x12345678, 0x4321};
  memcpy(data, "hello", 5);
  return 5;
}
int hal_web_send_to(int, const uint8_t* data, size_t n, const HalWebPeer* peer) {
  assert(peer->address == 0x12345678 && peer->port == 0x4321);
  discoveryReply.assign(reinterpret_cast<const char*>(data), n);
  return n;
}
int hal_web_shutdown(int) { return 0; }
int hal_web_close(int fd) {
  if (fd < 4) pipes[fd].closed = true;
  return 0;
}
#endif
bool hal_web_copy_file(int fd, const char* path) {
  auto& b = host::files.at(path)->bytes;
  return hal_web_send(fd, reinterpret_cast<const uint8_t*>(b.data()), b.size(), 0) == static_cast<int>(b.size());
}
void xp_web_sha1(XpWebText k, XpWebText g, uint8_t* out) { digest(k.data, k.len, g.data, g.len, out); }
uint32_t xp_web_address(bool ap) {
  const auto ip = ap ? WiFi.softAPIP() : WiFi.localIP();
  uint32_t address;
  auto* bytes = reinterpret_cast<unsigned char*>(&address);
  assert(std::sscanf(ip.address, "%hhu.%hhu.%hhu.%hhu", bytes, bytes + 1, bytes + 2, bytes + 3) == 4);
  return address;
}
bool xp_web_forget_family(const char*) { std::abort(); }
void* xp_web_plugins_new() { return new std::string; }
void xp_web_plugins_delete(void* p) { delete static_cast<std::string*>(p); }
void xp_web_scan_begin(void*, const char* const*, XpPluginLocationOps* ops) {
  *ops = {nullptr,
          [](void*, size_t) { return false; },
          [](void*) { return false; },
          [](void*) { return false; },
          [](void*, char*, size_t) -> size_t { return 0; },
          [](void*, const char*) { return false; },
          [](void*, XpPluginSpan, XpPluginSpan, bool, bool, bool) {}};
}
size_t xp_web_scan_finish(void*) { return 0; }
bool xp_web_scan_sample(void*, size_t, XpWebPluginEntry*) { std::abort(); }
void xp_web_scan_keep(void*, size_t, size_t) { std::abort(); }
XpWebText xp_web_manifest(void*, const char*, size_t) { std::abort(); }
}
#include "Physical.inc"
extern "C" {
size_t xp_servers_count() { return 0; }
// A card without dictionary folders.
void* xp_settings_folders_new(XpDictionaryRegistry* io) {
  static int folders;
  *io = {nullptr,
         [](void*, uint8_t, const uint8_t*) { return false; },
         [](void*, uint8_t, uint8_t*) { return uint8_t{0}; },
         [](void*, uint8_t) {},
         [](void*, const uint8_t*) { return false; },
         [](void*, const uint8_t*, size_t, const uint8_t*, size_t) {},
         [](void*, uint8_t, const uint8_t*) {}};
  return &folders;
}
size_t xp_settings_folders_count(const void*) { return 0; }
void xp_settings_folders_swap(void*, size_t, size_t) { std::abort(); }
const char* xp_settings_folder(const void*, size_t) { return ""; }
void xp_settings_folders_delete(void*) {}
// The sync rows of the settings page, with nothing set.
const KOReaderStorage XP_KO_STORAGE{[](void*, uint32_t) { return XpSyncValue{}; }, [](uint32_t, uint8_t, XpSyncSpan) {},
                                    nullptr, nullptr};
}
#ifdef XP_WEB_LOOPBACK
#include "Loopback.inc"
#else
static std::string unhex(const std::string& in) {
  if (in == "-") return {};
  auto nibble = [](char ch) { return ch <= '9' ? ch - '0' : ch - 'a' + 10; };
  std::string out;
  for (size_t i = 0; i < in.size(); i += 2) out.push_back(nibble(in[i]) * 16 + nibble(in[i + 1]));
  return out;
}
static std::string hex(const std::string& in) {
  return host::hex(reinterpret_cast<const uint8_t*>(in.data()), in.size());
}
int main() {
  std::string line;
  while (std::getline(std::cin, line)) {
    std::istringstream input(line);
    char mode;
    size_t count, pumps;
    std::string http, ws;
    input >> mode >> splitAt >> quota >> pumps >> count >> http >> ws;
    assert(input && count <= 3);
    host::trace.clear();
    host::files.clear();
    host::now = 1000;
    host::connected = true;
    host::add("/", "", true);
    host::add("/books", "", true);
    host::add("/books/a.epub", "original");
    host::add("/book.epub", "abc");
    host::add("/folder", "", true);
    if (mode == 'P') {
      host::add("/plugins/p", "", true);
      host::add("/plugins/p/main.js", "abc");
    }
    host::cancelled = mode == 'C';
    abortInput = mode == 'D';
    WiFi.mode = mode == 'A' ? 2 : 1;
    discoveryReply.clear();
    requests.clear();
    nextRequest = 0;
    replies.clear();
    std::istringstream connections(http);
    while (std::getline(connections, http, ',')) requests.push_back(unhex(http));
    pipes[0] = {requests.at(nextRequest++)};
    for (size_t i = 1; i < 4; ++i) pipes[i] = {i <= count ? unhex(ws) : ""};
    assert(xp_test_web_pumps(pumps));
    assert(!live);
    std::cout << hex(replies);
    for (auto& p : pipes) {
      assert(!p.accepted || p.closed);
      std::cout << hex(p.out) << '|';
    }
    std::cout << hex(discoveryReply) << '|';
    for (auto& [path, node] : host::files)
      std::cout << hex(path) << ':' << node->directory << ':' << hex(node->bytes) << ';';
    std::cout << '|';
    for (auto& trace : host::trace) std::cout << hex(trace) << ';';
    std::cout << '\n';
  }
}
#endif
