#pragma once

#include <WString.h>
#include <xp_plugin.h>

#include <functional>
#include <string>
#include <utility>
#include <vector>

#include "PluginValue.h"

namespace freeink {
class SecureHttpClient;
}

// Shared primitives of the SD-plugin declarative HTTP vocabulary, split out of
// PluginCatalogActivity so non-UI consumers (the plugin event drain) can run
// manifest-declared requests without the catalog screen. Substitution variable
// sets stay with the callers — each context ({page}/{query} vs {event.*})
// builds its own — while template mechanics, token/config storage, and the
// bounded transport live here.
namespace pluginhttp {

using Headers = std::vector<std::pair<std::string, std::string>>;

// --- JSON / template helpers ---

// Resolves a dotted path against a parsed document.
Value resolvePath(const Value& node, const std::string& dotted);

// String or integral variant as text; "" for anything else.
std::string variantToString(const Value& v);

// Replaces every occurrence of `key` in `s` with `value`.
void substituteAll(std::string& s, const char* key, const std::string& value);

// Reads a manifest "headers" object into name/value pairs.
void readHeaders(const Value& node, Headers& out);

// One declarative HTTP request as manifests express it. Shared by the catalog
// auth/poll groups and the event handlers so the {url, method, body, headers}
// shape is parsed in exactly one place.
struct RequestSpec {
  std::string url, method, body;
  Headers headers;
};

// Fills `out` from a manifest request node ({url, method, body, headers}).
XpPluginRequest requestOutput(RequestSpec& out);
void readRequest(const Value& node, const char* defaultMethod, RequestSpec& out);

// Percent-encodes a query value ('/' included).
std::string urlEncodeQuery(const std::string& s);

// Returns an escaped request URL, or an empty string when it needs no escaping.
std::string escapeUrl(const std::string& url);

// --- token / config files ---

// A manifest file path: relative paths live in the plugin's own folder
// ("token.json" -> "<pluginDir>/token.json"); absolute and empty pass through.
std::string inPluginDir(const std::string& pluginDir, const char* path);

// Reads the token at `path` (dotted) from the JSON file at `file`.
// An empty `file` means a token-less plugin: returns true with `out` empty.
bool loadTokenFromFile(const std::string& file, const std::string& path, std::string& out);

// Used by sidecars and outbox rewrites. An incomplete buffer leaves the file untouched.
bool saveTextFile(const char* path, const char* text);

// Writes `value` at `path` into `file`, building the nesting the read path
// expects. Failed serialization or storage replacement keeps the previous file.
bool saveTokenToFile(const std::string& file, const std::string& path, const std::string& value);

// Loads a flat JSON config file into {cfg.KEY} pairs. Missing file = empty.
void loadConfigFile(const std::string& file, Headers& out);
extern const XpPluginFiles files;
XpPluginSpan readToken(const void* file, void* buffer);

// Synchronous exchange scratch owned by the Rust outbox driver.
bool prepareExchange(void* storage, const std::string& url, const std::string& method, const std::string& body,
                     const Headers& headers, const char* dest, const std::function<bool()>& abort, XpPluginSpan path,
                     XpPluginTransport& ops);
void releaseExchange(void* storage);

// --- bounded transport ---
// `session` is an optional caller-owned TLS session reused across requests
// (repeated handshakes permanently fragment the heap); pass nullptr to use a
// per-call stack client.

// Collects one checked DRAM buffer, capped at maxResponse. Returns HTTP status
// (including OAuth polling's 4xx bodies), or -1 on OOM, truncation, or transport failure.
// responseHeaders (optional) receives the response headers in receive order,
// duplicates kept. shouldAbort (optional) is polled in every wait loop.
int request(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
            const std::string& body, const Headers& headers, String& out, size_t maxResponse,
            Headers* responseHeaders = nullptr, const std::function<bool()>& shouldAbort = nullptr);

// Same request, nothing buffered: onStart gets the status, the headers and the
// body length (-1 if unknown) once, before the first body bytes; onData gets
// each piece as it arrives. Either returning false stops the request. Returns
// the status, or -1 if the request failed or onStart refused it. `complete` is
// false if the body was cut short or a callback stopped it.
using StreamStart = std::function<bool(int status, const Headers& headers, long contentLength)>;
using StreamData = std::function<bool(const uint8_t* data, size_t len)>;
int requestStream(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                  const std::string& body, const Headers& headers, const StreamStart& onStart, const StreamData& onData,
                  bool& complete, const std::function<bool()>& shouldAbort = nullptr);

// Same request, body streamed to a file on SD instead of DRAM.
int requestToFile(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                  const std::string& body, const Headers& headers, const char* destPath, size_t maxResponse,
                  const std::function<bool()>& shouldAbort = nullptr);

// Password-grant token mint: runs the (already-substituted) auth request and
// extracts the token at `tokenPath` from a 2xx JSON response.
bool mintPasswordToken(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                       const std::string& body, const Headers& headers, const std::string& tokenPath,
                       std::string& outToken, const std::function<bool()>& shouldAbort = nullptr);

}  // namespace pluginhttp
