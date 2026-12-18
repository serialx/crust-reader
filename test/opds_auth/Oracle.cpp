#include "Script.h"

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
