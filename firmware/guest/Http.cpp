// The guest owns std::string and HalFile placement objects. URL parsing,
// requests, response bytes and all socket operations belong to Rust.
#include <HalStorage.h>

#include "network/HttpTransfer.h"
#include "network/OpdsHttpPhysical.h"

extern "C" {
bool board_http_begin(void*, XpHttpBytes);
void board_http_config(void*, uint32_t, XpHttpBytes, XpHttpBytes, XpHttpBytes, XpHttpBytes);
void board_http_add(void*, XpHttpBytes, XpHttpBytes);
int32_t board_http_send(void*, const char*, XpHttpBytes, const XpHttpAttemptCallbacks*, XpHttpResponseFacts*);
XpHttpBytes board_http_get(void*, const char*, bool);
bool board_http_at(void*, size_t, XpHttpBytes*, XpHttpBytes*);
}

namespace {
using httptransfer::ClientStorage;
struct Loan : ClientStorage {
  std::string answer;
  HalFile file;
};
ClientStorage& slot(void* storage) { return *static_cast<ClientStorage*>(storage); }
Loan& loan(void* storage) { return static_cast<Loan&>(slot(storage)); }
const char* path(XpHttpNativeText text) { return static_cast<const std::string*>(text.native_string)->c_str(); }
std::string readHeader(void* storage, const char* key, bool combined) {
  const auto data = board_http_get(slot(storage).session, key, combined);
  return data.length ? std::string(reinterpret_cast<const char*>(data.data), data.length) : std::string{};
}
bool acquire(void* storage, XpHttpNativeText url) {
  auto& s = slot(storage);
  s.session = board_client_open(false);
  return s.session && board_http_begin(s.session, url.bytes);
}
void release(void* storage) {
  board_client_close(slot(storage).session);
  slot(storage).session = nullptr;
}
void configure(void* storage, const XpHttpSdkConfiguration* options) {
  static constexpr char version[] = CROSSPOINT_VERSION;
  board_http_config(slot(storage).session, options->timeout_ms, options->user_agent,
                    {reinterpret_cast<const uint8_t*>(version), sizeof(version) - 1},
                    options->basic_auth ? options->username.bytes : XpHttpBytes{},
                    options->basic_auth ? options->password.bytes : XpHttpBytes{});
}
void addHeader(void* storage, XpHttpNativeText name, XpHttpNativeText value) {
  board_http_add(slot(storage).session, name.bytes, value.bytes);
}
int32_t send(void* storage, const char* method, XpHttpBytes body, const XpHttpAttemptCallbacks* callbacks,
             XpHttpResponseFacts* output) {
  auto& s = slot(storage);
  // The first chunk can open a file named by Content-Disposition. Return
  // the header to its owner before delivering that chunk, also on a resume.
  struct Attempt {
    void* storage;
    std::string* disposition;
    const XpHttpAttemptCallbacks* caller;
  } attempt{storage, s.disposition, callbacks};
  XpHttpAttemptCallbacks forwarding{&attempt,
                                    [](void* raw, XpHttpBytes bytes, const XpHttpResponseFacts* facts) {
                                      auto& a = *static_cast<Attempt*>(raw);
                                      if (a.disposition && facts->status >= 200 && facts->status < 300) {
                                        auto value = readHeader(a.storage, "content-disposition", true);
                                        if (!value.empty() || facts->status != 206) *a.disposition = std::move(value);
                                        a.disposition = nullptr;
                                      }
                                      return a.caller->chunk(a.caller->context, bytes, facts);
                                    },
                                    [](void* raw) {
                                      auto& caller = *static_cast<Attempt*>(raw)->caller;
                                      return caller.should_abort && caller.should_abort(caller.context);
                                    }};
  const auto status = board_http_send(s.session, method, body, &forwarding, output);
  if (s.challenge) *s.challenge = readHeader(storage, "www-authenticate", true);
  return status;
}
void responseHeader(void* storage, const char* key, XpHttpTextStorageRetireP19* text, XpHttpMutableText* output) {
  *output = httptransfer::mutableText(*new (text) std::string(readHeader(storage, key, false)));
}
constexpr XpHttpSdkLeaves sdk{acquire, release, configure, addHeader, send, responseHeader};
constexpr XpHttpFileLeaves files{
    [](void* file, XpHttpNativeText dest) {
      return Storage.openFileForWrite("HTTP", path(dest), *static_cast<HalFile*>(file));
    },
    [](void* file, XpHttpBytes data) { return static_cast<HalFile*>(file)->write(data.data, data.length); },
    [](void* storage, bool release) {
      auto& file = *static_cast<HalFile*>(storage);
      if (release)
        file = HalFile{};
      else if (file.isOpen())
        file.close();
    },
    [](XpHttpNativeText dest) { return Storage.remove(path(dest)); },
    [](XpHttpNativeText from, XpHttpNativeText to) { return Storage.replaceFile(path(from), path(to)); }};
constexpr XpHttpRadioLeaves power{[](int32_t* current) -> int32_t {
                                    *current = 0;
                                    return 0;
                                  },
                                  [](int32_t) -> int32_t {
                                    board_wifi_awake();
                                    return 0;
                                  }};
constexpr XpHttpDiagnosticsRetireZ1 diagnostics{};
constexpr XpHttpLeaves services{&sdk, &files, &power, &httptransfer::textLeaves, &diagnostics};
}  // namespace

const XpHttpLeaves& httptransfer::leaves() { return services; }
const XpOpdsHttp XP_OPDS_HTTP{
    [](void* block, size_t count, const XpHttpLeaves** out) -> void* {
      if (!block || count < sizeof(Loan) || reinterpret_cast<uintptr_t>(block) % alignof(Loan)) return nullptr;
      *out = &services;
      return static_cast<ClientStorage*>(new (block) Loan{});
    },
    [](void* client) { std::destroy_at(&loan(client)); },
    [](void* client, bool arm) {
      auto& s = loan(client);
      if (arm) s.answer.clear();
      s.challenge = arm ? &s.answer : nullptr;
      return httptransfer::nativeText(s.answer).bytes;
    },
    [](void* client, size_t i, XpHttpBytes* name, XpHttpBytes* value) {
      return board_http_at(slot(client).session, i, name, value);
    },
    [](void*) {},
    [](void* client) -> void* { return &loan(client).file; }};

extern "C" const XpHttpLeaves* board_http_leaves() { return &services; }
