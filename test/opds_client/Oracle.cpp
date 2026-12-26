#include <FetchOrigin.h>
#include <HttpText.h>
#include <OpdsClient.h>
#include <network/HttpDownloader.h>
#include <network/HttpTransfer.h>
#include <network/OpdsHttpTransport.h>
#include <util/UrlUtils.h>

#include <array>
#include <cassert>
#include <cstring>
#include <iostream>

#include "../opds_auth/Script.h"
#include "network/OpdsHttpPhysical.h"
#include "xp_catalog_physical.h"

namespace {
using namespace freeink::opds;
// Nine case fields, then the server's two custom header rows.
using Fields = std::array<std::string, 13>;
using Bytes = XpHttpBytes;
using Native = XpHttpNativeText;
bool active;
bool rejectBegin;
bool implicit;
size_t allocations, failAt, writes;
// The Rust download retry's sign-in is running, and the injected fault
// landed inside it.
bool signingIn, signInFault;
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

// OpdsBookBrowserActivity::persistTokens at f02a9e88d:950-962 with
// OPDS_TOKENS.put(tokenKey(), tokens) recorded field by field.
// With OPDS_PERSIST_OUT set, each case's writes go to that file as one
// hex-encoded line for test/settings_store opds-credentials. A static
// buffer keeps the record outside the allocation meter.
char persisted[1 << 20];
size_t persistedLength, persistedCount;
void recordHex(std::string_view s) {
  static constexpr char digits[] = "0123456789abcdef";
  assert(persistedLength + 2 * s.size() + 8 < sizeof(persisted));
  persisted[persistedLength++] = '"';
  for (const unsigned char c : s) {
    persisted[persistedLength++] = digits[c >> 4];
    persisted[persistedLength++] = digits[c & 15];
  }
  persisted[persistedLength++] = '"';
}
void persist(const OpdsClient& client, const std::string& key) {
  persisted[persistedLength++] = persistedCount++ ? ',' : ' ';
  persisted[persistedLength++] = '[';
  recordHex(key);
  for (const auto& value : {client.accessToken(), client.refreshToken(), client.refreshUrl()}) {
    persisted[persistedLength++] = ',';
    recordHex(value);
  }
  persisted[persistedLength++] = ']';
  field("persist");
  field(key);
  field(client.accessToken());
  field(client.refreshToken());
  field(client.refreshUrl());
  ++writes;
}

void oracle(const Fields& in) {
  const auto& [kind, url, user, pass, lang, access, refresh, endpoint, root, n0, v0, n1, v1] = in;
  // onEnter at f02a9e88d:88-110 with OpdsServer::activeCustomHeaders and
  // the token row read from OPDS_TOKENS.get(tokenKey()).
  const std::string key = root + '\x1f' + user;
  std::vector<HttpDownloader::Header> active;
  active.reserve(2);
  for (const auto& [name, value] : {std::pair{n0, v0}, std::pair{n1, v1}})
    if (!name.empty()) active.emplace_back(name, value);
  const auto normalizedUrl = root.empty() ? std::string() : UrlUtils::buildUrl(root, {});
  OpdsHttpTransport transport;
  OpdsClient client(transport);
  client.setServer(normalizedUrl, user, pass, active);
  client.setTokens(access, refresh, endpoint);
  client.resetAuthState();
  client.setAcceptLanguage(lang);
  client.onStatus([](void*, ClientPhase phase) { number(static_cast<unsigned>(phase)); }, nullptr);
  // fetchFeed at f02a9e88d:230-245: persist when an auth handshake ran.
  const auto fetchFeed = [&](OpdsFeedParser& parser) {
    const auto status = client.fetchFeed(url, parser);
    if (client.tokensDirty()) persist(client, key);
    return status;
  };
  if (kind == "reload") {
    OpdsFeedParser first;
    assert(fetchFeed(first) == OpdsClient::FetchStatus::Ok);
    assert(!first.takeEntries().empty());
  }
  const bool book = kind == "book";
  if (kind == "download") {
    auth(client.downloadAuth(url));
    number(client.authenticateDownload(url));
  } else if (book) {
    // OpdsBookBrowserActivity::downloadBook at f02a9e88d:466-497. The
    // device sends the file through CatalogActivity::downloadFile, which
    // adds only the heap gate, progress and the cancel flag.
    const bool cancelDownload = false;
    int lastDownloadStatus = 0;
    std::string statusMessage = "Book title";
    HttpDownloader::DownloadError result;
    for (int attempt = 0; attempt < 2; ++attempt) {
      {
        const freeink::opds::HttpAuth dlAuth = client.downloadAuth(url);
        std::vector<HttpDownloader::Header> headers = dlAuth.headers;
        if (!dlAuth.bearer.empty()) headers.push_back({"Authorization", "Bearer " + dlAuth.bearer});
        // CatalogActivity::downloadFile at f02a9e88d:186-203.
        lastDownloadStatus = 0;
        result = HttpDownloader::downloadToFile(url, "/book.epub", nullptr, nullptr, dlAuth.username, dlAuth.password,
                                                headers);
        if (result == HttpDownloader::HTTP_ERROR || result == HttpDownloader::UNAUTHORIZED)
          lastDownloadStatus = HttpDownloader::lastStatus();
      }
      if (attempt != 0 || result != HttpDownloader::UNAUTHORIZED || HttpDownloader::lastStatus() != 401 ||
          HttpDownloader::lastAnswerRedirected() || freeink::fetchOrigin(url) != freeink::fetchOrigin(normalizedUrl) ||
          cancelDownload)
        break;
      std::string title = std::move(statusMessage);
      const bool authenticated = client.authenticateDownload(url);
      statusMessage = std::move(title);
      if (client.tokensDirty()) persist(client, key);
      if (cancelDownload) {
        result = HttpDownloader::ABORTED;
        break;
      }
      if (!authenticated) break;
    }
    assert(statusMessage == "Book title");
    number(result);
    number(lastDownloadStatus);
    number(HttpDownloader::lastStatus());
    number(HttpDownloader::lastAnswerRedirected());
  } else if (kind == "cover") {
    // loadDetailCover at f02a9e88d:885-890.
    const freeink::opds::HttpAuth auth = client.downloadAuth(url);
    std::vector<HttpDownloader::Header> headers = auth.headers;
    if (!auth.bearer.empty()) headers.push_back({"Authorization", "Bearer " + auth.bearer});
    number(HttpDownloader::downloadToFile(url, "/cover.jpg", nullptr, nullptr, auth.username, auth.password, headers));
  } else if (kind == "license") {
    // downloadLcpBook at f02a9e88d:528-546.
    std::string licenseText;
    int status = 0;
    HttpDownloader::FetchOptions options;
    const freeink::opds::HttpAuth auth = client.downloadAuth(url);
    options.username = auth.username;
    options.password = auth.password;
    options.bearer = auth.bearer;
    options.headers = auth.headers;
    options.statusOut = &status;
    constexpr size_t MAX_LICENSE_BYTES = 256 * 1024;
    const bool ok = HttpDownloader::fetchUrl(
        url,
        [&licenseText](const uint8_t* data, size_t len) {
          if (licenseText.size() + len > MAX_LICENSE_BYTES) return false;
          licenseText.append(reinterpret_cast<const char*>(data), len);
          return true;
        },
        options);
    number(ok);
    number(status);
    field(licenseText);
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
    const auto status = fetchFeed(parser);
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
  // A book transfer reports its own status above; the catalog client keeps
  // a separate one in Rust.
  if (!book) {
    number(HttpDownloader::lastStatus());
    number(HttpDownloader::lastAnswerRedirected());
  }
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

freeink::SecureHttpClient& client(void* storage) {
  return *std::launder(
      reinterpret_cast<freeink::SecureHttpClient*>(static_cast<httptransfer::ClientStorage*>(storage)->bytes));
}

bool acquire(void* storage, Native url) {
  assert(!active);
  new (static_cast<httptransfer::ClientStorage*>(storage)->bytes) freeink::SecureHttpClient;
  if (reload && checking) {
    if (step == 0) firstGet = rustLive;
    if (step == 1) assert(rustLive == firstGet);  // old arena, rows and links are gone before TLS
  }
  active = true;
  if (rejectBegin) {
    rejectBegin = false;
    return false;
  }
  record(url.bytes);
  return true;
}
void release(void* storage) {
  assert(active);
  std::destroy_at(&client(storage));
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
  client(storage).setReply(*last);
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
  // Book, cover and license cases write files; record each operation.
  static const XpHttpFileLeaves files{[](void*, Native path) -> bool {
                                        field("open");
                                        record(path.bytes);
                                        return true;
                                      },
                                      [](void*, XpHttpBytes b) -> size_t {
                                        field("write");
                                        record(b);
                                        return b.length;
                                      },
                                      [](void*, bool release) { field(release ? "release" : "close"); },
                                      [](Native path) -> bool {
                                        field("remove");
                                        record(path.bytes);
                                        return true;
                                      },
                                      [](Native from, Native to) -> bool {
                                        field("replace");
                                        record(from.bytes);
                                        record(to.bytes);
                                        return true;
                                      }};
  static const XpHttpLeaves table{&sdk, &files, &radio, &textLeaves, &log};
  return table;
}
}  // namespace httptransfer
namespace {
// CatalogPhysical.cpp transfer storage. The file leaves above record each
// operation, so the HalFile slot is only reserved space here.
struct CatalogTransfer {
  httptransfer::ClientStorage client;
  alignas(8) std::byte file[64];
  std::string disposition;
};
static_assert(sizeof(CatalogTransfer) <= XP_CATALOG_TRANSFER_WORDS * sizeof(void*) && alignof(CatalogTransfer) <= 8);
}  // namespace

extern "C" {
// The shell's downloadFile reads only the heap facts and the transfer
// storage. Both heap facts clear the floors, as on a device with room.
const XpCatalogPhysical XP_CATALOG_PHYSICAL{
    .heap = [](uint8_t) -> uint32_t { return 200000; },
    .transfer_init =
        [](void* storage, XpCatalogTransfer* out, uint8_t disposition) {
          auto* transfer = new (storage) CatalogTransfer{};
          if (disposition) transfer->client.disposition = &transfer->disposition;
          *out = {&transfer->client, &transfer->file};
        },
    .transfer_disposition = [](const void* storage) -> XpHttpBytes {
      const auto& value = static_cast<const CatalogTransfer*>(storage)->disposition;
      return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
    },
    .transfer_destroy = [](void* storage) { std::destroy_at(static_cast<CatalogTransfer*>(storage)); },
};
const XpHttpLeaves* harnessLeaves() { return &httptransfer::leaves(); }
void traceNumber(uint32_t n) { number(n); }
void traceField(Bytes b) { record(b); }
void tokenWrite() { ++writes; }
void signIn(bool active) { signingIn = active; }
bool allocateRust(size_t n) {
  if (++allocations == failAt) {
    signInFault = signingIn;
    return false;
  }
  largest = std::max(largest, n);
  rustLive += n;
  live += n;
  peak = std::max(peak, live);
  return true;
}
void freeRust(size_t n) {
  rustLive -= n;
  live -= n;
}
bool candidate(const Bytes*, bool);
void hostChecks(size_t* sizes);
}

namespace {
void checkLoans() {
  alignas(uintptr_t) std::byte block[128 * sizeof(uintptr_t)];
  const XpHttpLeaves* leaves = nullptr;
  const auto& api = XP_OPDS_HTTP;
  assert(!api.init(block, 1, &leaves));
  assert(!api.init(block + 1, sizeof(block) - 1, &leaves));
  assert(!leaves);
  void* handle = api.init(block, sizeof(block), &leaves);
  assert(handle && leaves == &httptransfer::leaves());
  auto& storage = *static_cast<httptransfer::ClientStorage*>(handle);
  assert(!storage.challenge && !storage.disposition);
  api.challenge(handle, true);
  *storage.challenge = "sample";
  assert(api.challenge(handle, false).length == 6 && !storage.challenge);
  assert(api.challenge(handle, true).length == 0);
  assert(api.challenge(handle, false).length == 0);

  for (size_t count : {64, 0, 2}) {
    freeink::Reply reply{};
    for (size_t i = 0; i < count; ++i) reply.headers.emplace_back("repeat", std::string(48, 'a' + i % 26));
    new (storage.bytes) freeink::SecureHttpClient;
    client(handle).setReply(reply);
    const auto baseline = live;
    Bytes key{}, value{};
    for (size_t i = 0; i < count; ++i) {
      assert(api.at(handle, i, &key, &value));
      // Mutating the fake after the first lookup must not affect any view.
      if (i == 0) {
        for (auto& h : reply.headers) h.second.front() = '!';
      }
      assert(key.length == 6 && std::memcmp(key.data, "repeat", 6) == 0);
      assert(value.length == 48 && value.data[0] == 'a' + i % 26);
    }
    assert(!api.at(handle, count, &key, &value));
    api.close(handle);
    assert(live == baseline);
    std::destroy_at(&client(handle));
  }
  api.destroy(handle);
}
}  // namespace

int main(int argc, char** argv) {
  if (argc == 2 && std::string_view(argv[1]) == "--sizes") {
    size_t sizes[5];
    const size_t baseline = live;
    checkLoans();
    rejectBegin = true;
    hostChecks(sizes);
    assert(!rejectBegin && !active && live == baseline && rustLive == 0);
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
    std::array<Bytes, 13> input;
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
    largest = 0;
    peak = base;
    checking = false;
    reload = fields[0] == "reload";
    persistedLength = persistedCount = 0;
    oracle(fields);
    if (const char* out = std::getenv("OPDS_PERSIST_OUT"); out && persistedCount) {
      if (FILE* f = std::fopen(out, "a")) {
        std::fprintf(f, "{\"seed\":[],\"writes\":[%.*s]}\n", static_cast<int>(persistedLength), persisted);
        std::fclose(f);
      }
    }
    checking = true;
    assert(!active && step == script.size() && live == base);
    const size_t sdkLargest = largest;
    const size_t sdkPeak = peak - base;
    const auto expected = trace;
    const size_t baseline = live;
    size_t absorbed = 0, signInFaults = 0;
    const auto run = [&](size_t fault) {
      step = writes = allocations = 0;
      last = nullptr;
      failAt = fault;
      signingIn = signInFault = false;
      trace.clear();
      largest = 0;
      peak = baseline;
      const bool ok = candidate(input.data(), wolf);
      // Every fault releases all memory and ends the case with the memory
      // error (candidate returns false). That includes a fault inside
      // downloadBook's retry sign-in: it is not absorbed as "not signed
      // in" with the 401 result. A token write before the failing
      // allocation is the shipping order: fetchFeed and downloadBook
      // persist before the caller sees the error.
      assert(fault != 0 || ok);
      assert(!active && live == baseline && rustLive == 0);
      if (fault && ok) ++absorbed;
      if (signInFault) {
        assert(!ok);
        ++signInFaults;
      }
      if (fault) assert(allocations >= fault);
    };
    run(0);
    if (step != script.size() || trace != expected) {
      std::cerr << "trace mismatch at byte "
                << (std::mismatch(expected.begin(), expected.end(), trace.begin(), trace.end()).first -
                    expected.begin())
                << "\n";
      return 1;
    }
    const size_t rustLargest = largest;
    const size_t rustPeak = peak - baseline;
    const auto count = allocations;
    for (size_t i = 1; i <= count; ++i) {
      run(i);
    }
    std::cout << sdkPeak << " " << rustPeak << " " << count << " " << absorbed << " " << signInFaults << " "
              << sdkLargest << " " << rustLargest << std::endl;
  }
}
