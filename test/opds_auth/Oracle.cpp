#include <OpdsAuthDoc.h>
#include <OpdsClient.h>
#include <OpdsImplicitAuth.h>
#include <OpdsLoginForm.h>
#include <SecureHttpClient.h>

#include <cassert>
#include <iostream>
#include <string_view>

// Count requested live bytes during a single call. Script and recording
// storage are prepared before measurement and never grow during the call.
static size_t live, peak;
struct alignas(std::max_align_t) Size {
  size_t bytes;
};
void* operator new(size_t n) {
  auto* block = static_cast<Size*>(malloc(sizeof(Size) + n));
  if (!block) throw std::bad_alloc();
  block->bytes = n;
  live += n;
  peak = std::max(peak, live);
  return block + 1;
}
void operator delete(void* p) noexcept {
  if (!p) return;
  auto* block = static_cast<Size*>(p) - 1;
  live -= block->bytes;
  free(block);
}
void operator delete(void* p, size_t) noexcept { operator delete(p); }

namespace {
std::vector<freeink::Reply> script;
size_t step;
std::string trace;
void number(uint32_t n) {
  for (int i = 0; i < 4; ++i) trace.push_back(static_cast<char>(n >> (8 * i)));
}
void field(std::string_view s) {
  number(s.size());
  trace.append(s);
}
uint32_t readNumber() {
  uint32_t n = 0;
  for (int i = 0; i < 4; ++i) n |= static_cast<uint32_t>(std::cin.get()) << (8 * i);
  assert(std::cin);
  return n;
}
std::string readField() {
  std::string s(readNumber(), 0);
  std::cin.read(s.data(), s.size());
  assert(std::cin);
  return s;
}
}  // namespace

namespace freeink {
// Inert Arduino transport underneath the SDK URL helpers.
SecureClient::~SecureClient() = default;
int SecureClient::connect(IPAddress, uint16_t) { abort(); }
int SecureClient::connect(const char*, uint16_t) { abort(); }
size_t SecureClient::write(uint8_t) { abort(); }
size_t SecureClient::write(const uint8_t*, size_t) { abort(); }
int SecureClient::available() { abort(); }
int SecureClient::read() { abort(); }
int SecureClient::read(uint8_t*, size_t) { abort(); }
int SecureClient::peek() { abort(); }
void SecureClient::flush() { abort(); }
void SecureClient::stop() {}
uint8_t SecureClient::connected() { return 0; }

bool SecureHttpClient::begin(const std::string& url) {
  if (!UrlClient::begin(url)) return false;
  field(url);
  return true;
}
void SecureHttpClient::addHeader(const std::string& name, const std::string& value) {
  field(name);
  field(value);
}
int SecureHttpClient::sendRequest(const char* method, const uint8_t* body, size_t len, const DataCallback& sink) {
  field("");
  field(method);
  field({len ? reinterpret_cast<const char*>(body) : "", len});
  assert(step < script.size());
  reply = &script[step++];
  for (size_t pos = 0; pos < reply->page.size(); pos += 257) {
    assert(sink(reinterpret_cast<const uint8_t*>(reply->page.data() + pos),
                std::min<size_t>(257, reply->page.size() - pos)));
  }
  return reply->status;
}
std::string SecureHttpClient::getHeader(const std::string& name) const {
  for (const auto& h : getHeaders())
    if (h.first == name) return h.second;
  return {};
}
}  // namespace freeink

namespace {
using namespace freeink::opds;
struct Challenge : OpdsTransport {
  int requests = 0;
  bool redirected = false;
  HttpResult get(const std::string&, const HttpAuth& auth, const char*, const char*, bool probe,
                 const OpdsDataSink&) override {
    ++requests;
    assert(auth.headers.size() == 1);
    assert(auth.username.empty() == probe && auth.password.empty() == probe && auth.bearer.empty());
    return {false, 401, "Basic", redirected};
  }
  bool postForm(const std::string&, const std::string&, std::string&, int&) override { abort(); }
  std::string resolveUrl(const std::string&, const std::string&) override { abort(); }
};

// HttpAuth and 401 admission are OpdsClient policy, separate from SSO.
void checkOrigins() {
  Challenge http;
  OpdsClient client(http);
  std::string root = "https://a.test/feed";
  client.setServer(root, "reader", "fixture", {{"X-Test", "one"}});
  assert(client.authenticateDownload("HTTPS://A.test:443/file"));
  assert(client.downloadAuth(root).password == "fixture");
  client.setTokens("sample", "", "");
  assert(client.downloadAuth(root).bearer == "sample");
  for (const auto* url : {"https://b.test/", "http://a.test/", "https://a.test:8443/"}) {
    auto auth = client.downloadAuth(url);
    assert(auth.username.empty() && auth.password.empty() && auth.bearer.empty() && auth.headers.empty());
    assert(!client.authenticateDownload(url));
  }
  assert(http.requests == 1);
  client.setTokens("", "", "");
  http.redirected = true;
  OpdsFeedParser parser;
  assert(client.fetchFeed(root, parser) == OpdsClient::FetchStatus::AuthFailed);
  assert(http.requests == 2);
}

void run(const std::string& kind, const std::string& data, const std::string& user, const std::string& pass) {
  if (kind == "doc") {
    OpdsAuthDoc d;
    number(parseOpdsAuthDocument(data.data(), data.size(), d));
    number(d.hasBasic);
    number(d.hasOauthPassword);
    number(d.hasOauthImplicit);
    field(d.tokenUrl);
    field(d.refreshUrl);
    field(d.implicitUrl);
  } else if (kind == "field") {
    std::string value;
    number(extractJsonStringField(data.data(), data.size(), user.c_str(), value));
    field(value);
  } else if (kind == "form") {
    auto f = buildOpdsLoginForm(data.data(), data.size(), user, pass);
    number(f.found);
    number(f.hasPassword);
    field(f.action);
    field(f.body);
  } else {
    assert(kind == "flow");
    std::string token;
    bool ok = opdsImplicitAuthenticate(data, user, pass, token);
    field("");
    number(ok);
    field(token);
  }
}
}  // namespace

int main() {
  checkOrigins();
  trace.reserve(2 << 20);
  while (std::cin.peek() != EOF) {
    auto kind = readField(), data = readField(), user = readField(), pass = readField();
    script.clear();
    for (auto n = readNumber(); n; --n) {
      freeink::Reply reply{static_cast<int>(readNumber()), {}, readField()};
      for (auto h = readNumber(); h; --h) {
        auto key = readField();
        reply.headers.emplace_back(key, readField());
      }
      script.push_back(std::move(reply));
    }
    step = 0;
    trace.clear();
    const size_t baseline = peak = live;
    run(kind, data, user, pass);
    assert(live == baseline);
    number(peak - baseline);
    number(trace.size() + 4);
    std::cout.write(trace.data(), trace.size());
  }
}
