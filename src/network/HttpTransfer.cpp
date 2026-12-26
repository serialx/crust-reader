#include "HttpTransfer.h"

#include <Arduino.h>
#include <HalStorage.h>
#include <Logging.h>
#include <SecureHttpClient.h>
#include <esp_wifi.h>

#include <cstring>
#include <memory>
#include <new>

namespace httptransfer {
namespace {
const std::string& string(const XpHttpNativeText& value) {
  return *static_cast<const std::string*>(value.native_string);
}
freeink::SecureHttpClient& client(void* storage) {
  return *std::launder(
      reinterpret_cast<freeink::SecureHttpClient*>(static_cast<httptransfer::ClientStorage*>(storage)->bytes));
}
// cppcheck-suppress passedByValueCallback // Rust's C ABI passes XpHttpNativeText by value.
bool acquire(void* storage, XpHttpNativeText url) {
  auto* http = new (static_cast<httptransfer::ClientStorage*>(storage)->bytes) freeink::SecureHttpClient;
  return http->begin(string(url));
}
void release(void* storage) { std::destroy_at(&client(storage)); }
void configure(void* storage, const XpHttpSdkConfiguration* configuration) {
  auto& http = client(storage);
  http.setTimeout(configuration->timeout_ms);
  if (configuration->insecure) http.setInsecure();
  // Rust selects the agent prefix; this translation unit supplies the build identity.
  {
    constexpr char version[] = CROSSPOINT_VERSION;
    std::string agent(configuration->user_agent.length + sizeof(version) - 1, '\0');
    std::memcpy(agent.data(), configuration->user_agent.data, configuration->user_agent.length);
    std::memcpy(agent.data() + configuration->user_agent.length, version, sizeof(version) - 1);
    http.setUserAgent(agent);
  }
  if (configuration->basic_auth) http.setBasicAuth(string(configuration->username), string(configuration->password));
}
// cppcheck-suppress passedByValueCallback // Rust's C ABI passes both text descriptors by value.
void addHeader(void* storage, XpHttpNativeText name, XpHttpNativeText value) {
  client(storage).addHeader(string(name), string(value));
}
XpHttpResponseFacts facts(const freeink::SecureHttpClient& http) {
  return {http.getStatus(), http.getContentLength(), http.hasContentLength(), http.responseComplete(), http.aborted()};
}
int32_t send(void* storage, const char* method, XpHttpBytes body, const XpHttpAttemptCallbacks* callbacks,
             XpHttpResponseFacts* output) {
  auto& http = client(storage);
  struct Attempt {
    freeink::SecureHttpClient& http;
    std::string* disposition;
    const XpHttpAttemptCallbacks* callbacks;
  } attempt{http, static_cast<httptransfer::ClientStorage*>(storage)->disposition, callbacks};
  const auto onChunk = [&attempt](const uint8_t* bytes, size_t length) {
    const auto response = facts(attempt.http);
    if (attempt.disposition && attempt.http.getStatus() >= 200 && attempt.http.getStatus() < 300) {
      auto value = attempt.http.getCombinedHeader("content-disposition");
      if (!value.empty() || attempt.http.getStatus() != 206) *attempt.disposition = std::move(value);
      attempt.disposition = nullptr;
    }
    return attempt.callbacks->chunk(attempt.callbacks->context, {bytes, length}, &response);
  };
  freeink::SecureHttpClient::AbortCallback shouldAbort;
  if (callbacks->should_abort) {
    shouldAbort = [callbacks] { return callbacks->should_abort(callbacks->context); };
  }
  const int status = http.sendRequest(method, body.data, body.length, onChunk, shouldAbort);
  if (auto* challenge = static_cast<httptransfer::ClientStorage*>(storage)->challenge)
    *challenge = http.getCombinedHeader("www-authenticate");
  *output = facts(http);
  return status;
}
void responseHeader(void* storage, const char* name, XpHttpTextStorageRetireP19* text, XpHttpMutableText* output) {
  auto* value = new (text) std::string(client(storage).getHeader(name));
  *output = mutableText(*value);
}
// cppcheck-suppress passedByValueCallback // Rust's C ABI passes the path descriptor by value.
bool openWrite(void* file, XpHttpNativeText path) {
  return Storage.openFileForWrite("HTTP", string(path).c_str(), *static_cast<HalFile*>(file));
}
size_t write(void* file, XpHttpBytes bytes) { return static_cast<HalFile*>(file)->write(bytes.data, bytes.length); }
void close(void* storage, bool releaseHandle) {
  auto& file = *static_cast<HalFile*>(storage);
  if (releaseHandle)
    file = HalFile{};
  else if (file.isOpen())
    file.close();
}
// cppcheck-suppress passedByValueCallback // Rust's C ABI passes the path descriptor by value.
bool remove(XpHttpNativeText path) { return Storage.remove(string(path).c_str()); }
// cppcheck-suppress passedByValueCallback // Rust's C ABI passes both path descriptors by value.
bool replace(XpHttpNativeText from, XpHttpNativeText to) {
  return Storage.replaceFile(string(from).c_str(), string(to).c_str());
}
int32_t getPowerSave(int32_t* mode) {
  wifi_ps_type_t value;
  const auto error = esp_wifi_get_ps(&value);
  if (error == ESP_OK) *mode = value;
  return error;
}
int32_t setPowerSave(int32_t mode) { return esp_wifi_set_ps(static_cast<wifi_ps_type_t>(mode)); }
constexpr XpHttpSdkLeaves sdkLeaves{acquire, release, configure, addHeader, send, responseHeader};
constexpr XpHttpFileLeaves fileLeaves{openWrite, write, close, remove, replace};
constexpr XpHttpRadioLeaves radioLeaves{getPowerSave, setPowerSave};
#if defined(ARDUINO)
constexpr XpHttpDiagnosticsRetireZ1 diagnostics{};
#else
// Native transfer probes retain the host observer ABI.
extern "C" void xp_test_http_diagnostic(XpHttpDiagnostic, XpHttpBytes, XpHttpBytes, size_t, size_t);
constexpr XpHttpDiagnosticsRetireZ1 diagnostics{xp_test_http_diagnostic};
#endif
constexpr XpHttpLeaves physicalLeaves{&sdkLeaves, &fileLeaves, &radioLeaves, &textLeaves, &diagnostics};
}  // namespace
const XpHttpLeaves& leaves() { return physicalLeaves; }
}  // namespace httptransfer
