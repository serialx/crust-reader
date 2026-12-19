// Run each case on the native activity and on the Rust owner over the same
// recording HTTP client and memory SD card, then compare the step codes, the
// full HTTP and SD trace, and every file byte for byte. Request material stays
// inside this program: a difference prints only the case, the line index and
// hashes.
#include <HalStorage.h>
#include <SecureHttpClient.h>

#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <string>
#include <vector>

struct PluginCatalogActivity;
PluginCatalogActivity* nativeOpen(const char* manifestPath, int session);
int nativeStep(PluginCatalogActivity*, char step);
void nativeClose(PluginCatalogActivity*);
int nativeDownload(PluginCatalogActivity*, const std::string* fields, std::string* detail);
extern "C" {
struct Oracle;
Oracle* xp_plugin_credential_oracle_open(size_t index, uint8_t session);
int32_t xp_plugin_credential_oracle_step(Oracle*, uint8_t step);
void xp_plugin_credential_oracle_close(Oracle*);
struct OracleSpan {
  const uint8_t* data;
  size_t len;
};
int32_t xp_plugin_credential_oracle_download(Oracle*, const OracleSpan* fields, OracleSpan* detail);
}

size_t largestBlock = 1 << 20;
extern "C" size_t heap_caps_get_largest_free_block(uint32_t) { return largestBlock; }

namespace {
constexpr char DIR[] = "/plugins/demo";
constexpr char MANIFEST[] = "/plugins/demo/device.json";

struct Reply {
  int status;
  std::string body;
  bool complete = true;
};
struct Case {
  std::string name, manifest;
  std::vector<std::pair<std::string, std::string>> files;
  std::vector<Reply> replies;
  std::string steps = "f";
  int session = 2;
  std::string fault;
  size_t largest = 1 << 20;
  std::vector<std::string> dirs;
  // Scripted file GET results: HttpDownloader number and HTTP status.
  std::vector<std::pair<uint32_t, int32_t>> files_ = {};
  std::vector<std::string> item = {"Book One", "A. Writer", "id-1", "https://books.test/f/1.epub"};
};
struct Result {
  bool opened = false;
  std::vector<int> codes;
  std::vector<std::string> trace;
  std::map<std::string, std::vector<uint8_t>> files;
  size_t replies = 0;
};

void stage(const Case& c) {
  oracle::reset();
  oracle::dirs = {"/plugins", DIR};
  for (const auto& d : c.dirs) oracle::dirs.insert(d);
  oracle::files[MANIFEST] = {c.manifest.begin(), c.manifest.end()};
  for (const auto& [path, text] : c.files) oracle::files[path] = {text.begin(), text.end()};
  oracle::responses.clear();
  oracle::responseIndex = 0;
  for (const auto& r : c.replies) {
    oracle::Response response;
    response.status = r.status;
    response.chunks = {r.body};
    response.length = r.body.size();
    response.complete = r.complete;
    oracle::responses.push_back(response);
  }
  largestBlock = 1 << 20;
}

const Case* current;
size_t fileIndex;
std::string text(OracleSpan s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
}  // namespace

// The transfer boundary of both owners: record the file GET, answer from the case.
extern "C" uint32_t credential_oracle_file(OracleSpan url, OracleSpan dest, OracleSpan user, OracleSpan password,
                                           const OracleSpan* headers, size_t count, int32_t* status) {
  std::string line = "file-get " + text(url) + " dest " + text(dest) + " basic " + text(user) + ":" + text(password);
  for (size_t i = 0; i < count; ++i) line += " header " + text(headers[2 * i]) + "=" + text(headers[2 * i + 1]);
  oracle::trace.push_back(line);
  const auto& results = current->files_;
  const auto [code, http] = fileIndex < results.size() ? results[fileIndex] : std::pair<uint32_t, int32_t>{0, 200};
  ++fileIndex;
  *status = http;
  return code;
}

namespace {
// A download step: the finishing work after a good file GET (cache, library,
// events) is not part of the credential comparison, so the trace stops at the
// last file GET. The failure detail is compared.
template <class Download>
int downloadStep(Download download) {
  const size_t start = oracle::trace.size();
  std::string detail;
  const int code = download(&detail);
  if (code == 0) {
    for (size_t i = oracle::trace.size(); i > start; --i)
      if (oracle::trace[i - 1].starts_with("file-get ")) {
        oracle::trace.resize(i);
        break;
      }
  }
  oracle::trace.push_back("detail " + detail);
  return code;
}

template <class Open, class Step, class Close>
Result run(const Case& c, Open open, Step step, Close close) {
  current = &c;
  fileIndex = 0;
  stage(c);
  Result r;
  auto* host = open();
  if (!host) return r;
  r.opened = true;
  // Compare from the first credential step; the manifest load is not part of it.
  oracle::trace.clear();
  oracle::fault = c.fault;
  largestBlock = c.largest;
  for (char s : c.steps) r.codes.push_back(step(host, s));
  close(host);
  r.trace = oracle::trace;
  r.files = oracle::files;
  r.replies = oracle::responseIndex + 1000 * fileIndex;
  return r;
}

unsigned hash(const std::string& s) { return oracle::hash(reinterpret_cast<const uint8_t*>(s.data()), s.size()); }
unsigned hash(const std::vector<uint8_t>& s) { return oracle::hash(s.data(), s.size()); }

bool same(const Case& c, const Result& n, const Result& r) {
  bool ok = n.opened == r.opened && n.codes == r.codes && n.replies == r.replies;
  if (!ok)
    printf("DIFF %s outcome opened=%d/%d steps=%zu/%zu replies=%zu/%zu\n", c.name.c_str(), n.opened, r.opened,
           n.codes.size(), r.codes.size(), n.replies, r.replies);
  for (size_t i = 0; i < std::max(n.trace.size(), r.trace.size()); ++i) {
    const std::string a = i < n.trace.size() ? n.trace[i] : "", b = i < r.trace.size() ? r.trace[i] : "";
    if (a != b) {
      printf("DIFF %s trace line %zu native %08x rust %08x\n", c.name.c_str(), i, hash(a), hash(b));
      ok = false;
      break;
    }
  }
  for (const auto& [path, bytes] : n.files) {
    auto it = r.files.find(path);
    if (it == r.files.end() || it->second != bytes) {
      printf("DIFF %s file %s native %08x rust %08x\n", c.name.c_str(), path.c_str(), hash(bytes),
             it == r.files.end() ? 0u : hash(it->second));
      ok = false;
    }
  }
  for (const auto& [path, bytes] : r.files)
    if (!n.files.count(path)) {
      printf("DIFF %s file %s only in rust\n", c.name.c_str(), path.c_str());
      ok = false;
    }
  return ok;
}

// Counts only: HTTP requests, then file GETs, those with a header and those
// with a non-empty Basic pair.
std::string requests(const Result& r) {
  size_t n = 0, files = 0, headers = 0, basic = 0;
  for (const auto& line : r.trace) {
    n += line.starts_with("request ");
    if (!line.starts_with("file-get ")) continue;
    ++files;
    headers += line.find(" header ") != std::string::npos;
    basic += line.find(" basic :") == std::string::npos;
  }
  return std::to_string(n) + " file-gets=" + std::to_string(files) + "/" + std::to_string(headers) + "/" +
         std::to_string(basic);
}

std::string json(const std::string& browse, const std::string& auth, const std::string& token = "",
                 const std::string& extra = "") {
  return R"({"token":{"file":"token.json")" + token + R"(},"config":{"file":"config.json"},"browse":)" + browse +
         R"(,"auth":)" + auth + extra + "}";
}
const std::string BROWSE =
    R"({"url":"https://books.test/api?page={page}&t={token}","headers":{"Authorization":"Bearer {token}","X-Key":"{cfg.key}"}})";
const std::string PASSWORD =
    R"({"type":"password","request":{"url":"https://books.test/login","body":"user={cfg.user}&pass={cfg.pass}","headers":{"Content-Type":"application/x-www-form-urlencoded"}}})";
const std::string DEVICE =
    R"({"request":{"url":"https://books.test/device","body":"client=crust"},"poll":{"url":"https://books.test/poll","body":"code={device_code}"}})";
const std::string CONFIG = R"({"user":"reader","pass":"fixture&pass","key":"k1"})";
const std::string TOKEN_FILE = "/plugins/demo/token.json", CONFIG_FILE = "/plugins/demo/config.json";
const std::string MINTED = R"({"access_token":"minted-1","refresh":"r"})";

std::vector<Case> cases() {
  std::vector<Case> all;
  const auto add = [&](Case c) { all.push_back(std::move(c)); };
  const std::vector<std::pair<std::string, std::string>> configOnly{{CONFIG_FILE, CONFIG}};
  const std::vector<std::pair<std::string, std::string>> withToken{{CONFIG_FILE, CONFIG},
                                                                   {TOKEN_FILE, R"({"token":"old-1"})"}};
  const std::string pw = json(BROWSE, PASSWORD);

  // Password grant: stored, refreshed, refused and failing exchanges.
  add({"grant-mints-and-saves", pw, configOnly, {{200, MINTED}, {200, "[]"}}});
  add({"token-present", pw, withToken, {{200, "[]"}}});
  add({"token-401-regrant", pw, withToken, {{401, ""}, {200, MINTED}, {200, "[]"}}});
  add({"token-403-regrant", pw, withToken, {{403, ""}, {200, MINTED}, {200, "[]"}}});
  add({"regrant-refused", pw, withToken, {{401, ""}, {401, R"({"error":"bad"})"}}});
  add({"retry-still-401", pw, withToken, {{401, ""}, {200, MINTED}, {401, ""}}});
  add({"browse-500-no-regrant", pw, withToken, {{500, "x"}}});
  add({"grant-incomplete", pw, configOnly, {{200, MINTED, false}}});
  add({"grant-no-token-field", pw, configOnly, {{200, R"({"other":"x"})"}}});
  add({"grant-not-json", pw, configOnly, {{200, "<html>"}}});
  add({"grant-500", pw, configOnly, {{500, MINTED}}});
  add({"grant-oversize", pw, configOnly, {{200, std::string(9000, ' ') + MINTED}}});
  add({"grant-exact-cap", pw, configOnly, {{200, std::string(8192 - MINTED.size(), ' ') + MINTED}, {200, "[]"}}});
  add({"grant-transport-failure", pw, configOnly, {}});
  add({"grant-save-fails", pw, configOnly, {{200, MINTED}, {200, "[]"}}, "f", 2, "rewrite"});
  add({"grant-read-fault", pw, withToken, {{200, MINTED}, {200, "[]"}}, "f", 2, "read"});
  add({"grant-plain-http",
       json(R"({"url":"http://books.test/api?t={token}","headers":{"Authorization":"Bearer {token}"}})",
            R"({"type":"password","request":{"url":"http://books.test/login","body":"u={cfg.user}"}})"),
       configOnly,
       {{200, MINTED}, {200, "[]"}}});
  add({"grant-foreign-host",
       json(BROWSE, R"({"type":"password","request":{"url":"https://auth.other.test/token",)"
                    R"("body":"u={cfg.user}&p={cfg.pass}"}})"),
       configOnly,
       {{200, MINTED}, {200, "[]"}}});
  add({"grant-token-path",
       json(BROWSE, PASSWORD + R"(,"x":1)", R"(,"path":"auth.bearer")"),
       configOnly,
       {{200, MINTED}, {200, "[]"}}});
  add({"grant-custom-auth-path",
       json(BROWSE, R"({"type":"password","token_path":"data.jwt","request":{"url":"https://books.test/login"}})"),
       configOnly,
       {{200, R"({"data":{"jwt":"nested-1"}})"}, {200, "[]"}}});
  add({"grant-numeric-token", pw, configOnly, {{200, R"({"access_token":12345})"}, {200, "[]"}}});
  add({"second-fetch-reuses", pw, configOnly, {{200, MINTED}, {200, "[]"}, {200, "[]"}}, "ff"});
  add({"session-none", pw, withToken, {{401, ""}, {200, MINTED}, {200, "[]"}}, "f", 0});
  add({"session-fresh", pw, withToken, {{401, ""}, {200, MINTED}, {200, "[]"}}, "f", 1});

  // Stored token files the read must reject or keep.
  add({"token-empty-file", pw, {{CONFIG_FILE, CONFIG}, {TOKEN_FILE, ""}}, {{200, MINTED}, {200, "[]"}}});
  add({"token-2048",
       pw,
       {{CONFIG_FILE, CONFIG}, {TOKEN_FILE, R"({"token":")" + std::string(2048 - 12, 'a') + "\"}"}},
       {{200, "[]"}}});
  add({"token-2049",
       pw,
       {{CONFIG_FILE, CONFIG}, {TOKEN_FILE, R"({"token":")" + std::string(2049 - 12, 'a') + "\"}"}},
       {{200, MINTED}, {200, "[]"}}});
  add({"token-not-json", pw, {{CONFIG_FILE, CONFIG}, {TOKEN_FILE, "token"}}, {{200, MINTED}, {200, "[]"}}});
  add({"token-directory", pw, configOnly, {{200, MINTED}, {200, "[]"}}, "f", 2, "", 1 << 20, {TOKEN_FILE}});
  add({"token-low-heap", pw, withToken, {{200, MINTED}, {200, "[]"}}, "f", 2, "", 200});
  add({"config-missing", pw, {{TOKEN_FILE, R"({"token":"old-1"})"}}, {{200, "[]"}}});
  add({"config-odd-values",
       pw,
       {{CONFIG_FILE, R"({"user":7,"pass":null,"key":{"a":1},"key":"k2"})"}},
       {{200, MINTED}, {200, "[]"}}});
  add({"token-file-absolute",
       R"({"token":{"file":"/plugins/demo/abs.json"},"config":{"file":"config.json"},"browse":)" + BROWSE +
           R"(,"auth":)" + PASSWORD + "}",
       configOnly,
       {{200, MINTED}, {200, "[]"}}});
  add({"token-outside-plugin",
       R"({"token":{"file":"/.crosspoint/opds.json"},"browse":)" + BROWSE + R"(,"auth":)" + PASSWORD + "}",
       configOnly,
       {{200, MINTED}, {200, "[]"}}});

  // No grant: the stored token only, then the no-token screen.
  add({"device-no-token-401", json(BROWSE, DEVICE), {}, {{401, ""}}});
  add({"device-token-ok", json(BROWSE, DEVICE), withToken, {{200, "[]"}}});

  // Device-code sign-in: the poll saves the token.
  const std::string device = json(BROWSE, DEVICE);
  const std::string started = R"({"device_code":"dev-1","user_code":"USER","verification_uri":"https://v.test"})";
  add({"device-login",
       device,
       {},
       {{200, started}, {200, R"({"error":"authorization_pending"})"}, {200, MINTED}},
       "bpp"});
  add({"device-login-slow-down",
       device,
       {},
       {{200, started}, {200, R"({"error":"slow_down"})"}, {200, MINTED}},
       "bpp"});
  add({"device-login-denied", device, {}, {{200, started}, {200, R"({"error":"access_denied"})"}}, "bp"});
  add({"device-login-save-fails", device, {}, {{200, started}, {200, MINTED}}, "bp", 2, "rewrite"});
  add({"device-login-offline-poll", device, {}, {{200, started}}, "bp"});
  add({"device-begin-500", device, {}, {{500, started}}, "b"});
  add({"device-begin-no-code", device, {}, {{200, R"({"user_code":"USER"})"}}, "b"});
  add({"device-login-then-browse", device, {}, {{200, started}, {200, MINTED}, {200, "[]"}}, "bpf"});
  add({"device-login-plain-http",
       json(
           BROWSE,
           R"({"request":{"url":"http://books.test/device"},"poll":{"url":"http://books.test/poll?c={device_code}"}})"),
       {},
       {{200, started}, {200, MINTED}},
       "bp"});
  add({"device-custom-token-path",
       json(
           BROWSE,
           R"({"token_path":"t.v","request":{"url":"https://books.test/device"},"poll":{"url":"https://books.test/poll"}})",
           R"(,"path":"stored.at")"),
       withToken,
       {{200, started}, {200, R"({"t":{"v":"deep-1"}})"}},
       "bp"});

  // The file GET: bearer header, Basic pair, API hop and the 401 re-grant.
  const std::string dlDirect =
      R"(,"download":{"url":"{url}?t={token}","headers":{"Authorization":"Bearer {token}"},"username":"{cfg.user}","password":"{cfg.pass}","dest_dir":"/books"})";
  const std::string dlHop =
      R"(,"download":{"url":"https://books.test/resolve/{id}","headers":{"Authorization":"Bearer {token}"},"url_path":"link","dest_dir":"/books"})";
  const std::vector<std::pair<uint32_t, int32_t>> unauthorized{{4, 401}};
  add({"file-get-direct", json(BROWSE, PASSWORD, "", dlDirect), withToken, {}, "d"});
  add({"file-get-401-regrant",
       json(BROWSE, PASSWORD, "", dlDirect),
       withToken,
       {{200, MINTED}},
       "d",
       2,
       "",
       1 << 20,
       {},
       unauthorized});
  add({"file-get-401-regrant-fails",
       json(BROWSE, PASSWORD, "", dlDirect),
       withToken,
       {{401, ""}},
       "d",
       2,
       "",
       1 << 20,
       {},
       unauthorized});
  add({"file-get-403-twice",
       json(BROWSE, PASSWORD, "", dlDirect),
       withToken,
       {{200, MINTED}},
       "d",
       2,
       "",
       1 << 20,
       {},
       {{4, 403}, {4, 403}}});
  add({"file-get-401-device-code",
       json(BROWSE, DEVICE, "", dlDirect),
       withToken,
       {},
       "d",
       2,
       "",
       1 << 20,
       {},
       unauthorized});
  add({"file-get-http-error",
       json(BROWSE, PASSWORD, "", dlDirect),
       withToken,
       {},
       "d",
       2,
       "",
       1 << 20,
       {},
       {{1, 500}}});
  add({"file-get-plain-http",
       json(BROWSE, PASSWORD, "", dlDirect),
       withToken,
       {},
       "d",
       2,
       "",
       1 << 20,
       {},
       {},
       {"Book", "W", "id-2", "http://books.test/f/2.epub"}});
  add({"file-get-foreign-host",
       json(BROWSE, PASSWORD, "", dlDirect),
       withToken,
       {},
       "d",
       2,
       "",
       1 << 20,
       {},
       {},
       {"Book", "W", "id-3", "https://cdn.other.test/f/3.epub"}});
  add({"hop-relative", json(BROWSE, PASSWORD, "", dlHop), withToken, {{200, R"({"link":"/files/1.epub"})"}}, "d"});
  add({"hop-absolute-foreign",
       json(BROWSE, PASSWORD, "", dlHop),
       withToken,
       {{200, R"({"link":"https://cdn.other.test/1.epub"})"}},
       "d"});
  add({"hop-401-regrant",
       json(BROWSE, PASSWORD, "", dlHop),
       withToken,
       {{401, ""}, {200, MINTED}, {200, R"({"link":"/files/1.epub"})"}},
       "d"});
  add({"hop-relative-file-401",
       json(BROWSE, PASSWORD, "", dlHop),
       withToken,
       {{200, R"({"link":"/files/1.epub"})"}, {200, MINTED}},
       "d",
       2,
       "",
       1 << 20,
       {},
       unauthorized});
  add({"hop-500-detail",
       json(BROWSE, PASSWORD, "", dlHop),
       withToken,
       {{500, R"({"error":"quota exceeded for today"})"}},
       "d"});
  add({"hop-not-json", json(BROWSE, PASSWORD, "", dlHop), withToken, {{200, "<html>"}}, "d"});
  add({"grant-then-file-get", json(BROWSE, PASSWORD, "", dlDirect), configOnly, {{200, MINTED}, {200, "[]"}}, "fd"});

  // Manifest outcomes before any request.
  add({"xml-without-item", json(R"({"format":"xml","url":"https://books.test/feed"})", PASSWORD), withToken, {}});
  add({"browse-template-refused",
       json(
           R"({"url":"https://books.test/{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}"})",
           DEVICE),
       {{CONFIG_FILE, R"({"key":")" + std::string(2000, 'k') + "\"}"}, {TOKEN_FILE, R"({"token":"old-1"})"}},
       {{200, "[]"}}});
  add({"grant-template-refused",
       json(
           BROWSE,
           R"({"type":"password","request":{"url":"https://books.test/{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}{cfg.key}"}})"),
       {{CONFIG_FILE, R"({"key":")" + std::string(2000, 'k') + "\"}"}},
       {{200, MINTED}, {200, "[]"}}});
  return all;
}
}  // namespace

// The comparator must see a one-byte change in a token file and in a request
// line; otherwise every "equal" below means nothing.
void selfCheck(const Case& c, const Result& n) {
  Result file = n;
  auto& bytes = file.files.at(TOKEN_FILE);
  bytes.back() ^= 1;
  Result line = n;
  line.trace.back().push_back(' ');
  Case quiet = c;
  quiet.name = "self-check (expected)";
  if (same(quiet, n, file) || same(quiet, n, line)) {
    puts("self-check failed: a changed token file or trace line compared equal");
    std::exit(2);
  }
}

int main() {
  int failed = 0, count = 0;
  bool checked = false;
  for (const auto& c : cases()) {
    ++count;
    const Result n = run(
        c, [&] { return nativeOpen(MANIFEST, c.session); },
        [&](PluginCatalogActivity* a, char s) {
          if (s != 'd') return nativeStep(a, s);
          return downloadStep([&](std::string* detail) { return nativeDownload(a, c.item.data(), detail); });
        },
        nativeClose);
    const Result r = run(
        c, [&] { return xp_plugin_credential_oracle_open(0, static_cast<uint8_t>(c.session)); },
        [&](Oracle* o, char s) {
          if (s != 'd') return static_cast<int>(xp_plugin_credential_oracle_step(o, s));
          return downloadStep([&](std::string* detail) {
            OracleSpan fields[4], out{};
            for (int i = 0; i < 4; ++i)
              fields[i] = {reinterpret_cast<const uint8_t*>(c.item[i].data()), c.item[i].size()};
            const int code = xp_plugin_credential_oracle_download(o, fields, &out);
            *detail = text(out);
            return code;
          });
        },
        xp_plugin_credential_oracle_close);
    if (!same(c, n, r)) {
      ++failed;
      continue;
    }
    if (!checked && n.files.count(TOKEN_FILE) && !n.trace.empty()) {
      selfCheck(c, n);
      checked = true;
    }
    std::string codes;
    for (int code : n.codes) codes += std::to_string(code) + ",";
    auto token = n.files.find(TOKEN_FILE);
    printf("ok %s opened=%d codes=%s requests=%s token=%s\n", c.name.c_str(), n.opened, codes.c_str(),
           requests(n).c_str(), token == n.files.end() ? "none" : std::to_string(hash(token->second)).c_str());
  }
  printf("%d of %d cases equal\n", count - failed, count);
  return failed || !checked ? 1 : 0;
}
