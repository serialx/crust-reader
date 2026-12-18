#include <HttpText.h>
#include <OpdsClient.h>
#include <network/HttpDownloader.h>
#include <network/HttpTransfer.h>
#include <network/OpdsHttpTransport.h>
#include <util/UrlUtils.h>

#include <array>
#include <cassert>
#include <iostream>

#include "../opds_auth/Script.h"

namespace {
using namespace freeink::opds;
using Fields = std::array<std::string, 9>;
using Bytes = XpHttpBytes;
using Native = XpHttpNativeText;
bool active;
bool implicit;
size_t allocations, failAt, writes;
size_t rustLive;
bool reload;
bool checking;
size_t firstGet;
const freeink::Reply* last;
Bytes bytes(const std::string& s) { return httptransfer::nativeText(s).bytes; }
void record(Bytes b) { field({b.length ? reinterpret_cast<const char*>(b.data) : "", b.length}); }
void auth(const HttpAuth& a) {
  field(a.username);
  field(a.password);
  field(a.bearer);
  for (const auto& h : a.headers) {
    field(h.first);
    field(h.second);
  }
  field("");
}

void oracle(const Fields& in) {
  const auto& [kind, url, user, pass, lang, access, refresh, endpoint, root] = in;
  OpdsHttpTransport transport;
  OpdsClient client(transport);
  client.setServer(root, user, pass, {{"X-Proxy", "one"}, {"X-Other", "two"}});
  client.setTokens(access, refresh, endpoint);
  client.setAcceptLanguage(lang);
  client.resetAuthState();
  client.onStatus([](void*, ClientPhase phase) { number(static_cast<unsigned>(phase)); }, nullptr);
  if (kind == "reload") {
    OpdsFeedParser first;
    assert(client.fetchFeed(url, first) == OpdsClient::FetchStatus::Ok);
    assert(!first.takeEntries().empty());
  }
  if (kind == "download") {
    auth(client.downloadAuth(url));
    number(client.authenticateDownload(url));
  } else if (kind == "description") {
    std::string value;
    number(client.fetchSearchTemplate(url, value));
    field(value);
  } else if (kind == "publication") {
    OpdsPublication p;
    number(client.fetchPublication(url, p));
    field(p.title);
    field(p.author);
    field(p.acquisitionHref);
    field(p.coverHref);
  } else if (kind == "indirect") {
    std::string value;
    bool epub = false;
    number(client.resolveIndirect(url, value, epub));
    field(value);
    number(epub);
  } else {
    OpdsFeedParser parser;
    const auto status = client.fetchFeed(url, parser);
    number(static_cast<unsigned>(status));
    if (status == OpdsClient::FetchStatus::Ok) {
      field(parser.getFeedTitle());
      field(parser.getSearchTemplate());
      field(parser.getSearchDescriptionUrl());
      field(parser.getFirstPageUrl());
      field(parser.getPrevPageUrl());
      field(parser.getNextPageUrl());
      field(parser.getLastPageUrl());
      const auto rows = parser.takeEntries();
      number(rows.size());
      for (const auto& row : rows) {
        field(row.title);
        field(row.href);
      }
    }
  }
  number(HttpDownloader::lastStatus());
  number(HttpDownloader::lastAnswerRedirected());
  number(client.useBasicAuth());
  number(client.credentialsMissing());
  number(client.tokensDirty());
  if (client.tokensDirty()) {
    field(client.accessToken());
    field(client.refreshToken());
    field(client.refreshUrl());
  }
  for (const auto& target : {root, url, std::string("HTTPS://x@A.TEST:443/d"), std::string("http://a.test/d"),
                             std::string("https://a.test:444/d"), std::string("https://b.test/d")})
    auth(client.downloadAuth(target));
}

bool acquire(void*, Native url) {
  assert(!active);
  if (reload && checking) {
    if (step == 0) firstGet = rustLive;
    if (step == 1) assert(rustLive == firstGet);  // old arena, rows and links are gone before TLS
  }
  active = true;
  record(url.bytes);
  return true;
}
void release(void*) {
  assert(active);
  active = false;
}
void configure(void*, const XpHttpSdkConfiguration* c) {
  assert(c->insecure);
  implicit = c->timeout_ms == 30000;
  assert(implicit || c->timeout_ms == 60000);
  field("User-Agent");
  std::string agent(reinterpret_cast<const char*>(c->user_agent.data), c->user_agent.length);
  field(agent + "fixture");
  if (c->basic_auth) {
    field("Basic");
    record(c->username.bytes);
    record(c->password.bytes);
  }
}
void add(void*, Native name, Native value) {
  record(name.bytes);
  record(value.bytes);
}
int32_t send(void* storage, const char* method, Bytes body, const XpHttpAttemptCallbacks* callbacks,
             XpHttpResponseFacts* facts) {
  assert(active && step < script.size());
  field("");
  field(method);
  record(body);
  last = &script[step++];
  // Fault model: body delivery began under 200, then the final result
  // changed. Exercise reset after a finalized parser and FetchFailed.
  const bool late = last->status == 1401 || last->status == 1500;
  *facts = {late ? 200 : last->status, last->page.size(), true, true, false};
  if (auto* output = static_cast<httptransfer::ClientStorage*>(storage)->challenge) {
    output->clear();
    bool first = true;
    for (const auto& h : last->headers)
      if (h.first == "www-authenticate") {
        if (!first) *output += ", ";
        first = false;
        *output += h.second;
      }
  }
  const auto data = bytes(last->page);
  for (size_t i = 0; i < data.length; i += 257) {
    bool more = callbacks->chunk(callbacks->context, {data.data + i, std::min<size_t>(257, data.length - i)}, facts);
    if (!implicit) number(more);
    if (!more) break;
  }
  return late ? last->status - 1000 : last->status;
}
void header(void*, const char* key, XpHttpTextStorageRetireP19* slot, XpHttpMutableText* out) {
  for (auto& h : last->headers)
    if (h.first == key) {
      httptransfer::textLeaves.initialize_retire_p19(slot, h.second.size(), out);
      std::copy(h.second.begin(), h.second.end(), out->data);
      return;
    }
  httptransfer::textLeaves.initialize_retire_p19(slot, 0, out);
}
}  // namespace
namespace httptransfer {
const XpHttpLeaves& leaves() {
  static const XpHttpSdkLeaves sdk{acquire, release, configure, add, send, header};
  static const XpHttpRadioLeaves radio{[](int32_t* mode) {
                                         *mode = 1;
                                         return 0;
                                       },
                                       [](int32_t) { return 0; }};
  static const XpHttpDiagnosticsRetireZ1 log{[](XpHttpDiagnostic, Bytes, Bytes, size_t, size_t) {}};
  // The common transfer borrows this table even for a form. No file
  // operation belongs to a client handshake.
  static const XpHttpFileLeaves files{[](void*, Native) -> bool { abort(); },
                                      [](void*, XpHttpBytes) -> size_t { abort(); }, [](void*, bool) { abort(); },
                                      [](Native) -> bool { abort(); }, [](Native, Native) -> bool { abort(); }};
  static const XpHttpLeaves table{&sdk, &files, &radio, &textLeaves, &log};
  return table;
}
}  // namespace httptransfer
extern "C" {
void traceNumber(uint32_t n) { number(n); }
void traceField(Bytes b) { record(b); }
void tokenWrite() { ++writes; }
bool allocateRust(size_t n) {
  if (++allocations == failAt) return false;
  rustLive += n;
  live += n;
  peak = std::max(peak, live);
  return true;
}
void freeRust(size_t n) {
  rustLive -= n;
  live -= n;
}
Bytes currentChallenge(void* p) { return bytes(*static_cast<httptransfer::ClientStorage*>(p)->challenge); }
bool headerAt(void*, size_t i, Bytes* name, Bytes* value) {
  assert(active);
  if (i >= last->headers.size()) return false;
  auto& h = last->headers[i];
  *name = bytes(h.first);
  *value = bytes(h.second);
  return true;
}
bool candidate(const Bytes*, const XpHttpLeaves*, void*, bool);
void hostSizes(size_t* sizes);
}
int main(int argc, char** argv) {
  if (argc == 2 && std::string_view(argv[1]) == "--sizes") {
    size_t sizes[5];
    hostSizes(sizes);
    std::cout << "SDK client/auth/result " << sizeof(OpdsClient) << " " << sizeof(HttpAuth) << " " << sizeof(HttpResult)
              << "\n";
    std::cout << "Rust client/auth/result/http/login";
    for (auto size : sizes) std::cout << " " << size;
    std::cout << "\n";
    return 0;
  }
#ifdef FREEINK_NET_WOLFSSL
  constexpr bool wolf = true;
#else
  constexpr bool wolf = false;
#endif
  trace.reserve(2 << 20);

  while (std::cin.peek() != EOF) {
    Fields fields;
    std::array<Bytes, 9> input;
    for (size_t i = 0; i < fields.size(); ++i) {
      fields[i] = readField();
      input[i] = bytes(fields[i]);
    }
    script.clear();
    for (auto n = readNumber(); n; --n) {
      freeink::Reply r{static_cast<int>(readNumber()), {}, readField()};
      for (auto h = readNumber(); h; --h) {
        auto key = readField();
        r.headers.emplace_back(key, readField());
      }
      script.push_back(std::move(r));
    }
    const size_t base = live;
    step = 0;
    trace.clear();
    peak = base;
    checking = false;
    reload = fields[0] == "reload";
    oracle(fields);
    checking = true;
    assert(!active && step == script.size() && live == base);
    const size_t sdkPeak = peak - base;
    const auto expected = trace;
    const size_t baseline = live;
    const auto run = [&](size_t fault) {
      step = writes = allocations = 0;
      last = nullptr;
      failAt = fault;
      trace.clear();
      peak = baseline;
      {
        httptransfer::ClientStorage storage;
        std::string challengeValue;
        storage.challenge = &challengeValue;
        const bool ok = candidate(input.data(), &httptransfer::leaves(), &storage, wolf);
        assert(ok == (fault == 0));
      }
      assert(!active && live == baseline && rustLive == 0);
      if (fault) assert(!writes && allocations == fault);
    };
    run(0);
    if (step != script.size() || trace != expected) {
      std::cerr << "trace mismatch at byte "
                << (std::mismatch(expected.begin(), expected.end(), trace.begin(), trace.end()).first -
                    expected.begin())
                << "\n";
      return 1;
    }
    const size_t rustPeak = peak - baseline;
    const auto count = allocations;
    for (size_t i = 1; i <= count; ++i) {
      run(i);
    }
    std::cout << sdkPeak << " " << rustPeak << " " << count << std::endl;
  }
}
