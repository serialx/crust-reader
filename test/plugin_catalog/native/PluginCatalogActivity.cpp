#include "PluginCatalogActivity.h"

#include <Arduino.h>
#include <FreeInkUIIcon.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <JsonListParser.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <MD5Builder.h>
#include <Memory.h>
#include <SecureHttpClient.h>
#include <WiFi.h>
#include <XmlListParser.h>
#include <strings.h>

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <cstring>
#include <new>
#include <string_view>
#include <type_traits>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "PluginCatalogTemplate.h"
#include "activities/reader/DefinitionPayload.h"
#include "activities/settings/PluginHubInstallActivity.h"
#include "activities/util/ConfirmationActivity.h"
#include "activities/util/DetailsActivity.h"
#include "components/UITheme.h"
#include "network/HttpDownloader.h"
#include "network/ProtectedPaths.h"
#include "util/BookCacheUtils.h"
#include "util/FirmwareIdentity.h"
#include "util/PluginEvents.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"
#include "util/PluginValue.h"
#include "util/QrUtils.h"
#include "util/StringUtils.h"
#include "util/UrlUtils.h"

namespace fui = freeink::ui;

// Template/JSON/transport primitives shared with the plugin event drain.
using pluginhttp::resolvePath;
using pluginhttp::variantToString;

namespace {
constexpr size_t MAX_MANIFEST_SIZE = 8 * 1024;
// In-DRAM responses (auth, download-url hops) are small; the cap bounds a
// misbehaving server, not normal use.
constexpr size_t MAX_API_RESPONSE = 48 * 1024;
// Browse responses stream to this SD temp file instead of DRAM: one page of
// raw catalog JSON can run 60+ KB (BookFusion inlines heavy per-book
// metadata), and buffering that in a std::string aborts on low heap. Keep the
// response until leaving the catalog so downloads can release the parsed rows.
constexpr char BROWSE_TMP_PATH[] = "/.pcat_tmp.json";
constexpr size_t MAX_BROWSE_RESPONSE = 1024 * 1024;
constexpr int REQUEST_REFUSED = -2;
constexpr size_t MAX_BROWSE_LIST_INDEX_RESPONSE = 16 * 1024;
constexpr size_t MAX_BROWSE_LISTS = 64;
constexpr size_t MAX_ITEM_DETAILS_RESPONSE = 24 * 1024;
constexpr int MAX_PAGE_SIZE = 16;

// JsonListParser has six generic field slots. The compatibility and details
// passes store other fields in the slots they do not need.
constexpr auto COMPAT_FAMILY = JsonListParser::F_AUTHOR;
constexpr auto COMPAT_API_MIN = JsonListParser::F_ID;
constexpr auto COMPAT_REQUIRES = JsonListParser::F_URL;
constexpr auto DETAIL_DESCRIPTION = JsonListParser::F_URL;
constexpr auto DETAIL_REPOSITORY = JsonListParser::F_BASE;
constexpr auto DETAIL_PAGE_URL = JsonListParser::F_URL;
constexpr auto DETAIL_PAGE_FORMAT = JsonListParser::F_BASE;

std::string md5Hex(const std::string& text) {
  MD5Builder md5;
  md5.begin();
  md5.add(reinterpret_cast<const uint8_t*>(text.data()), text.size());
  md5.calculate();
  return md5.toString().c_str();
}

// Returns `override` unless it's empty, in which case `fallback` applies.
const std::string& pick(const std::string& override, const std::string& fallback) {
  return override.empty() ? fallback : override;
}

std::string_view trimCsvToken(std::string_view token) {
  while (!token.empty() && (token.front() == ' ' || token.front() == '	')) token.remove_prefix(1);
  while (!token.empty() && (token.back() == ' ' || token.back() == '	')) token.remove_suffix(1);
  return token;
}

// Calls fn(token) for each trimmed comma-separated token; stops early when fn returns false.
template <typename Fn>
bool allCsvTokens(std::string_view csv, Fn fn) {
  size_t start = 0;
  while (true) {
    size_t end = csv.find(',', start);
    if (end == std::string_view::npos) end = csv.size();
    if (!fn(trimCsvToken(csv.substr(start, end - start)))) return false;
    if (end == csv.size()) return true;
    start = end + 1;
  }
}

bool csvContainsToken(std::string_view csv, const std::string_view wanted) {
  return !allCsvTokens(csv, [wanted](const std::string_view token) { return token != wanted; });
}

bool matchesCsvRestriction(const std::string& restriction, const std::string_view current) {
  return restriction.empty() || csvContainsToken(restriction, current);
}

bool matchesPluginApiMinimum(const std::string& minimum) {
  if (minimum.empty()) return true;
  char* end = nullptr;
  const long parsed = strtol(minimum.c_str(), &end, 10);
  return end != minimum.c_str() && *end == '\0' && parsed >= 0 && parsed <= firmwareidentity::PLUGIN_API_VERSION;
}

bool matchesCapabilities(const std::string& required) {
  if (required.empty()) return true;
  return allCsvTokens(required, [](const std::string_view capability) {
    return !capability.empty() && csvContainsToken(firmwareidentity::PLUGIN_CAPABILITIES, capability);
  });
}

bool matchesListRequirements(const pluginhttp::Value& requirements) {
  if (requirements.kind() == XP_JSON_MISSING) return true;
  if (requirements.kind() != XP_JSON_ARRAY) return false;
  size_t count = 0, cursor = 0;
  pluginhttp::Value value;
  while (requirements.next(cursor, value)) {
    const auto capability = value.text();
    if (++count > 32 || capability.empty() || !csvContainsToken(firmwareidentity::PLUGIN_CAPABILITIES, capability))
      return false;
  }
  return true;
}

bool catalogEntryCompatible(const std::string& family, const std::string& apiMin,
                            const std::string& requiredCapabilities) {
  return matchesCsvRestriction(family, firmwareidentity::FAMILY) && matchesPluginApiMinimum(apiMin) &&
         matchesCapabilities(requiredCapabilities);
}

// Plugin folder name from its "<root>/<name>/device.json" manifest path.
std::string pluginNameFromManifestPath(const std::string& manifestPath) {
  const size_t slash = manifestPath.rfind('/');
  if (slash == std::string::npos || slash == 0) return "";
  const size_t parent = manifestPath.rfind('/', slash - 1);
  if (parent == std::string::npos) return "";
  return manifestPath.substr(parent + 1, slash - parent - 1);
}

std::string persistentNoticeId(pluginhttp::Value notice) {
  if (notice["once"].kind() != XP_JSON_TRUE) return {};
  const auto value = notice["id"].text();
  const char* id = value.c_str();
  constexpr size_t MAX_NOTICE_ID = 64;
  for (size_t i = 0; i <= MAX_NOTICE_ID; ++i) {
    const unsigned char c = static_cast<unsigned char>(id[i]);
    if (!c) return i ? std::string(id, i) : std::string{};
    if (c > 127 || (!std::isalnum(c) && c != '-' && c != '_' && c != '.')) return {};
  }
  return {};
}

std::string noticeMarkerDir(const std::string& pluginDir) {
  if (pluginDir.empty()) return {};
  return "/.crosspoint/notice_" + md5Hex(pluginDir);
}

std::string noticeMarkerPath(const std::string& manifestPath, const std::string& noticeId) {
  if (noticeId.empty() || pluginNameFromManifestPath(manifestPath).empty()) return {};
  const size_t slash = manifestPath.rfind('/');
  return noticeMarkerDir(manifestPath.substr(0, slash)) + "/" + md5Hex(noticeId) + ".ok";
}

// book.downloaded plugin event, fired after a catalog download lands on SD.
void emitBookDownloaded(const std::string& manifestPath, const std::string& path, const std::string& title) {
  if (!pluginevents::anySubscriber(pluginevents::Event::BookDownloaded)) return;
  const std::string plugin = pluginNameFromManifestPath(manifestPath);
  const pluginevents::Var vars[] = {{"path", path.c_str()}, {"title", title.c_str()}, {"plugin", plugin.c_str()}};
  pluginevents::emit(pluginevents::Event::BookDownloaded, vars, 3);
}

std::string httpStatusDetail(const int status) {
  char code[16];
  snprintf(code, sizeof(code), "HTTP %d", status);
  return code;
}

// "HTTP <status>", plus the reason a JSON answer gives in "error" or "message".
std::string httpFailureDetail(const int status, const String& body) {
  std::string detail = httpStatusDetail(status);
  pluginhttp::Value doc;
  if (!doc.parse({body.c_str(), body.length()})) return detail;
  std::string scratch;
  auto field = doc["error"];
  if (field.kind() != XP_JSON_STRING || field.view.len <= 2) field = doc["message"];
  if (field.kind() != XP_JSON_STRING) return detail;
  const auto reason = field.stringView(scratch);
  // Room for one short sentence on the error screen. Copy only that much (the
  // answer may hold KBs) and never cut a UTF-8 sequence.
  constexpr size_t MAX_REASON = 120;
  size_t len = reason.size();
  if (len > MAX_REASON) {
    len = MAX_REASON;
    while (len > 0 && (static_cast<unsigned char>(reason[len]) & 0xC0) == 0x80) len--;
  }
  if (len > 0) {
    detail += ": ";
    detail.append(reason.data(), len);
  }
  return detail;
}

// Streams the browse temp file through a catalog list parser (null on OOM).
// False when the reader cannot start or the document is malformed.
template <typename Parser>
bool streamBrowseFile(Parser* parser) {
  HalFile file;
  if (!parser || !Storage.openFileForRead("PCAT", BROWSE_TMP_PATH, file)) {
    LOG_ERR("PCAT", "Catalog list reader unavailable");
    return false;
  }
  if (parser->parse([](void* f, char* buf, size_t len) { return static_cast<HalFile*>(f)->read(buf, len); }, &file)) {
    return true;
  }
  LOG_ERR("PCAT", "Catalog list parse error");
  return false;
}

}  // namespace

namespace {
// Reads picker metadata, and classifies device manifests without making an
// events-only plugin look like an invalid catalog.
void readPluginMetadata(const std::string& path, PluginRef& ref, const bool classifyDevice = false) {
  std::string raw;
  if (!Storage.readFileToString("PCAT", path, MAX_MANIFEST_SIZE, raw)) return;
  pluginhttp::Value doc;
  if (!doc.parse(raw)) return;
  const auto title = doc["title"], description = doc["description"];
  if (title.kind() == XP_JSON_STRING) ref.title = title.text();
  if (description.kind() == XP_JSON_STRING) ref.description = description.text();
  if (ref.pickerValue.empty()) {
    auto version = doc["version"].text();
    if (version.starts_with('v') || version.starts_with('V')) version.erase(0, 1);
    // A valid version always outranks a missing one.
    if (version.size() <= 32 && PluginLocations::isNewerVersion(version, {})) ref.pickerValue = "v" + version;
  }
  if (classifyDevice) {
    const auto events = doc["events"];
    ref.deviceKind = PluginLocations::classifyDeviceManifest(!doc["browse"]["url"].text().empty(),
                                                             events.kind() == XP_JSON_OBJECT && events.size() > 0);
  }
}
bool catalogItemHasUpdate(const std::string& id, const std::string& version) {
  if (id.empty() || version.empty()) return false;
  const std::string dir = PluginLocations::findPluginDir(id.c_str());
  std::string raw;
  if (dir.empty() || !Storage.readFileToString("PCAT", dir + "/manifest.json", MAX_MANIFEST_SIZE, raw)) return false;
  pluginhttp::Value doc;
  return PluginLocations::isNewerVersion(version, doc.parse(raw) ? doc["version"].text() : std::string{});
}
}  // namespace

std::vector<PluginRef> discoverPlugins(const std::vector<PluginLocations::Entry>& entries) {
  std::vector<PluginRef> plugins;
  plugins.reserve(entries.size());
  for (const auto& e : entries) {
    PluginRef ref;
    ref.name = e.name;
    ref.dir = e.dir;
    ref.title = e.name;
    // Browser-only plugins (no device.json) stay listed so an install is
    // visibly installed, but carry no manifest to open (empty manifestPath).
    if (e.hasDevice) ref.manifestPath = e.dir + "/device.json";
    const std::string readmePath = e.dir + "/README.md";
    if (Storage.exists(readmePath.c_str())) ref.readmePath = readmePath;
    // manifest.json first, then device.json overrides (on-device authority).
    if (e.hasManifest) readPluginMetadata(e.dir + "/manifest.json", ref);
    if (e.hasDevice) readPluginMetadata(ref.manifestPath, ref, true);
    // Reserve the chevron for device-launchable catalogs, not README-only rows.
    if (ref.deviceKind == PluginLocations::DeviceKind::Catalog) {
      ref.pickerValue += ref.pickerValue.empty() ? ">" : " >";
    }
    plugins.push_back(std::move(ref));
  }
  std::sort(plugins.begin(), plugins.end(), [](const PluginRef& lhs, const PluginRef& rhs) {
    const bool lhsHub = lhs.name == "pluginhub";
    const bool rhsHub = rhs.name == "pluginhub";
    if (lhsHub != rhsHub) return lhsHub;
    const int titleOrder = strcasecmp(lhs.title.c_str(), rhs.title.c_str());
    return titleOrder != 0 ? titleOrder < 0 : strcasecmp(lhs.name.c_str(), rhs.name.c_str()) < 0;
  });
  return plugins;
}

bool PluginCatalogActivity::loadManifest() {
  std::string raw;
  if (!Storage.readFileToString("PCAT", manifestPath, MAX_MANIFEST_SIZE, raw)) return false;
  pluginhttp::Value doc;
  if (!doc.parse(raw)) return false;

  const std::string pluginDir = manifestPath.substr(0, manifestPath.rfind('/'));
  manifest.tokenFile = pluginhttp::inPluginDir(pluginDir, doc["token"]["file"].text().c_str());
  manifest.tokenPath = doc["token"]["path"].text("token");
  manifest.configFile = pluginhttp::inPluginDir(pluginDir, doc["config"]["file"].text().c_str());

  pluginhttp::Value browse = doc["browse"];
  manifest.browseFormat = browse["format"].text("json");
  pluginhttp::readRequest(browse, "GET", manifest.browseReq, &manifest.listsHeaders);
  manifest.itemsPath = browse["items"].text();
  manifest.titlePath = browse["fields"]["title"].text(manifest.isXmlList() ? "" : "title");
  manifest.authorPath = browse["fields"]["author"].text();
  manifest.idPath = browse["fields"]["id"].text();
  manifest.urlPath = browse["fields"]["url"].text();
  manifest.versionPath = browse["fields"]["version"].text();
  manifest.descriptionPath = browse["fields"]["description"].text();
  manifest.detailAuthorPath = browse["fields"]["detail_author"].text();
  manifest.repositoryPath = browse["fields"]["repository"].text();
  if (manifest.detailAuthorPath.empty()) manifest.detailAuthorPath = manifest.authorPath;
  manifest.detailsUrlPath = browse["fields"]["details_url"].text();
  manifest.detailsFormatPath = browse["fields"]["details_format"].text();
  // Version-tracked catalogs predate item details. Conventional field names
  // keep those manifests working while newer catalogs can map the fields explicitly.
  if (manifest.tracksInstalls()) {
    if (manifest.descriptionPath.empty()) manifest.descriptionPath = "description";
    if (manifest.repositoryPath.empty()) manifest.repositoryPath = "repository";
    if (manifest.detailsUrlPath.empty()) manifest.detailsUrlPath = "details.url";
    if (manifest.detailsFormatPath.empty()) manifest.detailsFormatPath = "details.format";
    if (manifest.detailAuthorPath.empty() || manifest.detailAuthorPath == manifest.descriptionPath) {
      manifest.detailAuthorPath = "author";
    }
  }
  pluginhttp::Value compatibility = browse["compatibility"];
  manifest.compatFamilyPath = compatibility["firmware_family"].text();
  manifest.compatApiMinPath = compatibility["plugin_api_min"].text();
  manifest.compatRequiresPath = compatibility["requires"].text();
  manifest.pageSize = browse["page_size"].integer(8);
  // Documented bounds: each row costs an Item (strings) and a screen slot.
  manifest.pageSize = std::clamp(manifest.pageSize, 1, MAX_PAGE_SIZE);
  manifest.browseListsUrl = browse["lists_url"].text();
  manifest.listsItemsPath = browse["lists_items"].text("lists");
  pluginhttp::Value listFields = browse["lists_fields"];
  manifest.listsTitlePath = listFields["title"].text("title");
  manifest.listsUrlPath = listFields["url"].text("url");
  manifest.listsIdPath = listFields["id"].text("id");
  manifest.listsRequiresPath = listFields["requires"].text("requires");
  manifest.browseLists.reserve(browse["lists"].size());
  const auto fixedLists = browse["lists"];
  size_t fixedCursor = 0;
  pluginhttp::Value l;
  while (fixedLists.next(fixedCursor, l)) {
    if (!matchesListRequirements(l["requires"])) continue;
    Manifest::BrowseList entry;
    entry.title = l["title"].text();
    entry.url = l["url"].text();
    entry.id = variantToString(l["id"]);
    entry.body = l["body"].text();
    pluginhttp::Value notice = l["notice"];
    entry.noticeId = persistentNoticeId(notice);
    entry.noticeTitle = notice["title"].text();
    entry.noticeMessage = notice["message"].text();
    entry.noticeConfirm = notice["confirm"].text();
    entry.noticeCancel = notice["cancel"].text();
    if (!entry.title.empty()) manifest.browseLists.push_back(std::move(entry));
  }
  manifest.fixedListCount = manifest.browseLists.size();
  manifest.searchUrl = browse["search"]["url"].text();
  manifest.searchBody = browse["search"]["body"].text();
  manifest.xmlItem = browse["item"].text();
  manifest.xmlContainer = browse["container_element"].text();
  manifest.xmlSkipSelf = browse["skip_self"].kind() == XP_JSON_TRUE;
  manifest.xmlResolveUrls = browse["resolve_urls"].kind() == XP_JSON_TRUE;
  manifest.xmlExtensions.reserve(browse["extensions"].size());
  const auto extensions = browse["extensions"];
  size_t extCursor = 0;
  pluginhttp::Value ext;
  while (extensions.next(extCursor, ext)) {
    if (ext.kind() == XP_JSON_STRING) manifest.xmlExtensions.emplace_back(ext.text());
  }

  pluginhttp::Value dl = doc["download"];
  pluginhttp::readRequest(dl, "GET", manifest.downloadReq);
  manifest.dlUrlPath = dl["url_path"].text();
  manifest.dlUser = dl["username"].text();
  manifest.dlPass = dl["password"].text();
  manifest.destDir = pluginhttp::inPluginDir(pluginDir, dl["dest_dir"].text().c_str());
  if (!manifest.destDir.empty() && !protectedpaths::isPluginPath(manifest.destDir)) {
    LOG_ERR("PCAT", "dest_dir outside plugin space: %s", manifest.destDir.c_str());
    return false;
  }
  manifest.filenameTpl = dl["filename"].text("{title}.epub");
  // Multi-file bundle install (generic): base URL + a files array per item.
  manifest.bundleBasePath = dl["bundle"]["base"].text();
  manifest.bundleFilesPath = dl["bundle"]["files"].text();
  manifest.bundleSubdir = dl["bundle"]["subdir"].text("{id}");
  // XML-list items already carry the file URL; default the template to it.
  if (manifest.isXmlList() && manifest.downloadReq.url.empty()) manifest.downloadReq.url = "{url}";
  manifest.sidecarPath = dl["sidecar"]["path"].text();
  manifest.sidecarBody = dl["sidecar"]["body"].text();

  pluginhttp::Value auth = doc["auth"];
  manifest.authType = auth["type"].text("device_code");
  pluginhttp::readRequest(auth["request"], "POST", manifest.authReq);
  pluginhttp::readRequest(auth["poll"], "POST", manifest.pollReq);
  manifest.authCodePath = auth["code_path"].text("user_code");
  manifest.authVerifyPath = auth["verify_url_path"].text("verification_uri");
  manifest.authDeviceCodePath = auth["device_code_path"].text("device_code");
  manifest.authIntervalPath = auth["interval_path"].text("interval");
  manifest.authExpiresPath = auth["expires_path"].text("expires_in");
  manifest.authTokenPath = auth["token_path"].text("access_token");
  manifest.authErrorPath = auth["error_path"].text("error");

  return !manifest.browseReq.url.empty();
}

bool PluginCatalogActivity::loadBrowseListIndex(int& status) {
  status = 200;
  if (manifest.browseListsUrl.empty()) return true;

  std::string url;
  std::vector<Manifest::BrowseList> rows;
  std::string origin;
  const auto fetch = [&] {
    String response;
    pluginhttp::Value doc;
    {
      pluginhttp::RequestSpec req;
      if (!buildRequest(req, manifest.browseListsUrl, "", manifest.listsHeaders)) {
        status = REQUEST_REFUSED;
        return false;
      }
      url = std::move(req.url);
      status =
          pluginhttp::request(session.get(), url, "GET", "", req.headers, response, MAX_BROWSE_LIST_INDEX_RESPONSE);
    }
    if (status < 200 || status >= 300) {
      LOG_ERR("PCAT", "browse list index fetch failed: status=%d %s", status, url.c_str());
      std::string().swap(url);
      return false;
    }
    if (!doc.parse({response.c_str(), response.length()})) {
      LOG_ERR("PCAT", "browse list index parse failed: %s", url.c_str());
      return false;
    }
    const auto lists = resolvePath(doc, manifest.listsItemsPath);
    if (lists.kind() != XP_JSON_ARRAY || lists.size() == 0) {
      LOG_ERR("PCAT", "browse list index has no lists: %s", url.c_str());
      return false;
    }

    rows.reserve(std::min(lists.size(), MAX_BROWSE_LISTS));
    size_t cursor = 0;
    pluginhttp::Value l;
    while (lists.next(cursor, l)) {
      if (rows.size() >= MAX_BROWSE_LISTS) {
        LOG_ERR("PCAT", "browse list index truncated to %u lists", static_cast<unsigned>(MAX_BROWSE_LISTS));
        break;
      }
      if (!matchesListRequirements(resolvePath(l, manifest.listsRequiresPath))) continue;
      Manifest::BrowseList entry;
      entry.title = variantToString(resolvePath(l, manifest.listsTitlePath));
      entry.url = variantToString(resolvePath(l, manifest.listsUrlPath));
      entry.id = variantToString(resolvePath(l, manifest.listsIdPath));
      entry.body = l["body"].text();
      pluginhttp::Value notice = l["notice"];
      entry.noticeId = persistentNoticeId(notice);
      entry.noticeTitle = notice["title"].text();
      entry.noticeMessage = notice["message"].text();
      entry.noticeConfirm = notice["confirm"].text();
      entry.noticeCancel = notice["cancel"].text();
      if (!entry.title.empty() && (!entry.url.empty() || !entry.id.empty())) {
        if (origin.empty() && UrlUtils::isServerPath(entry.url)) origin = UrlUtils::origin(url);
        rows.push_back(std::move(entry));
      }
    }
    return true;
  };
  if (!fetch() && !(authorizeRequest(status) && fetch())) {
    return false;
  }

  ResourceLock resources(*this);
  manifest.listOrigin = std::move(origin);
  if (manifest.fixedListCount == 0) {
    manifest.browseLists.swap(rows);
  } else {
    manifest.browseLists.resize(manifest.fixedListCount);
    manifest.browseLists.reserve(manifest.fixedListCount + rows.size());
    for (auto& row : rows) manifest.browseLists.push_back(std::move(row));
  }
  if (manifest.browseLists.size() == manifest.fixedListCount) {
    LOG_ERR("PCAT", "browse list index has no valid lists: %s", url.c_str());
    return false;
  }
  return true;
}

bool PluginCatalogActivity::saveToken(const std::string& value) {
  return pluginhttp::saveTokenToFile(manifest.tokenFile, manifest.tokenPath, value);
}

struct PluginCatalogActivity::Variables : plugincatalog::Template {
  char api[12], page[12], limit[12], offset[16];
  Sources sources;
  Variables(const PluginCatalogActivity& catalog, const Item* item)
      : Template(catalog.config, sources, item != nullptr) {
    snprintf(api, sizeof(api), "%d", firmwareidentity::PLUGIN_API_VERSION);
    snprintf(page, sizeof(page), "%d", static_cast<int>(catalog.ui.page));
    snprintf(limit, sizeof(limit), "%d",
             plugincatalogpaging::limitFor(catalog.browsePaging(), catalog.manifest.pageSize));
    snprintf(offset, sizeof(offset), "%llu",
             static_cast<unsigned long long>(std::max<int32_t>(1, catalog.ui.page) - 1) * catalog.manifest.pageSize);
    const bool inList =
        catalog.ui.current_list >= 0 && catalog.ui.current_list < static_cast<int>(catalog.manifest.browseLists.size());
    const std::string_view listId =
        inList ? std::string_view(catalog.manifest.browseLists[catalog.ui.current_list].id) : std::string_view{};
    sources.token = catalog.token;
    sources.family = firmwareidentity::FAMILY;
    sources.version = CROSSPOINT_VERSION;
    sources.capabilities = firmwareidentity::PLUGIN_CAPABILITIES;
    sources.api = api;
    sources.page = page;
    sources.limit = limit;
    sources.offset = offset;
    sources.listId = listId;
    sources.query = catalog.searchQuery;
    if (item) {
      sources.id = item->id;
      sources.title = item->title;
      sources.author = item->author;
      sources.url = item->url;
    }
  }
};

bool PluginCatalogActivity::buildRequest(pluginhttp::RequestSpec& out, std::string_view url, const std::string& body,
                                         const pluginhttp::Headers& headers, const Item* item, std::string_view prefix,
                                         bool poll, bool literalUrl, DownloadCredentials* credentials) const {
  Variables vars(*this, item);
  plugincatalog::Template literal;
  size_t remaining = 0;
  const auto field = [&](std::string_view lead, std::string_view text, bool escape, std::string* dest) {
    const plugincatalog::Template* resolver = escape && literalUrl ? &literal : &vars;
    if (!dest) return resolver->expand(lead, text, escape, remaining);
    // The full wire request fits. Measure this field again to reserve only its raw bytes.
    size_t spare = plugincatalog::MAX_REQUEST_BYTES;
    if (!resolver->expand(lead, text, false, spare)) return false;
    size_t size = plugincatalog::MAX_REQUEST_BYTES - spare;
    dest->reserve(size);
    return resolver->expand(lead, text, false, size, dest);
  };
  size_t user = 0, password = 0, basic = 0;
  if (credentials) {
    // A zero-byte probe stops on the first emitted byte. The transfer omits an incomplete pair.
    size_t probe = 0;
    if (!vars.expand({}, manifest.dlUser, false, probe) && !vars.expand({}, manifest.dlPass, false, probe)) {
      constexpr size_t overhead = sizeof("AuthorizationBasic ") - 1;
      constexpr size_t rawLimit = 3 * ((plugincatalog::MAX_REQUEST_BYTES - overhead) / 4) - 1;  // colon
      size_t raw = rawLimit;
      if (!vars.expand({}, manifest.dlUser, false, raw)) return false;
      user = rawLimit - raw;
      if (!vars.expand({}, manifest.dlPass, false, raw)) return false;
      password = rawLimit - raw - user;
      basic = overhead + 4 * ((user + password + 3) / 3);
    }
  }
  for (bool write : {false, true}) {
    remaining = plugincatalog::MAX_REQUEST_BYTES - basic;
    if (write && basic) {
      credentials->user.reserve(user);
      credentials->password.reserve(password);
      vars.expand({}, manifest.dlUser, false, user, &credentials->user);
      vars.expand({}, manifest.dlPass, false, password, &credentials->password);
    }
    if (write) out.headers.reserve(headers.size());
    for (size_t i = 0; i < headers.size(); ++i) {
      const auto& h = headers[i];
      if (h.first.size() > remaining) return false;
      remaining -= h.first.size();
      if (write) out.headers.emplace_back(h.first, "");
      if (!field({}, h.second, false, write ? &out.headers.back().second : nullptr)) return false;
    }
    if (poll) vars.add("{device_code}", authDeviceCode);
    if (!field(prefix, url, true, write ? &out.url : nullptr) || !field({}, body, false, write ? &out.body : nullptr))
      return false;
    if (poll) vars.removeLast();
  }
  return true;
}

bool PluginCatalogActivity::detailsRequest(std::string& url, std::string_view path, const Item& item) const {
  Variables vars(*this, &item);
  size_t remaining = plugincatalog::MAX_REQUEST_BYTES;
  bool rooted = false;
  if (!vars.expand({}, path, true, remaining, nullptr, nullptr, &rooted)) return false;
  size_t rawSpare = plugincatalog::MAX_REQUEST_BYTES;
  if (!vars.expand({}, path, false, rawSpare)) return false;
  size_t pathBytes = plugincatalog::MAX_REQUEST_BYTES - rawSpare;
  if (rooted) {
    Variables browse(*this, nullptr);
    plugincatalog::Origin origin;
    size_t bytes = SIZE_MAX;
    browse.expand(activeBrowseOrigin(), activeBrowseUrl(), true, bytes, nullptr, &origin);
    const size_t originBytes = origin.length();
    if (originBytes) {
      if (SIZE_MAX - bytes > remaining) return false;
      // Keep only the raw URL during the request. The transport escapes it for begin().
      url.reserve(originBytes + pathBytes);
      origin = {};
      bytes = originBytes;
      browse.expand(activeBrowseOrigin(), activeBrowseUrl(), false, bytes, &url, &origin);
      return vars.expand({}, path, false, pathBytes, &url);
    }
  }
  url.reserve(pathBytes);
  return vars.expand({}, path, false, pathBytes, &url);
}

bool PluginCatalogActivity::substituted(const std::string& tpl, std::string& out, const Item* item, size_t limit,
                                        std::string_view md5, std::string_view dest) const {
  Variables vars(*this, item);
  if (!md5.empty()) {
    vars.add("{md5}", md5);
    vars.add("{dest}", dest);
  }
  size_t remaining = limit;
  if (!vars.expand({}, tpl, false, remaining)) return false;
  size_t size = limit - remaining;
  out.clear();
  out.reserve(size);
  return vars.expand({}, tpl, false, size, &out);
}

std::string PluginCatalogActivity::downloadDir() const {
  for (const auto& kv : config) {
    if (kv.first != "dest_dir" || kv.second.empty()) continue;
    std::string dir = kv.second.front() == '/' ? kv.second : "/" + kv.second;
    while (dir.size() > 1 && dir.back() == '/') dir.pop_back();
    if (dir == "/") return "";  // SD root
    if (protectedpaths::isPluginPath(dir)) return dir;
    LOG_ERR("PCAT", "config dest_dir rejected: %s", kv.second.c_str());
  }
  return manifest.destDir;
}

PluginCatalogActivity::PluginCatalogActivity(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                             const bool rootMode)
    : CatalogActivity("PluginCatalog", renderer, mappedInput, XP_UI_CATALOG_PLUGINS), rootMode(rootMode) {}

PluginCatalogActivity::~PluginCatalogActivity() = default;

int PluginCatalogActivity::apiRequest(const pluginhttp::RequestSpec& req, String& out) {
  return pluginhttp::request(session.get(), req.url, req.method, req.body, req.headers, out, MAX_API_RESPONSE);
}

void PluginCatalogActivity::onEnter() {
  CatalogActivity::onEnter();
  if (!hasUiStorage()) return;
#ifdef CROSSPOINT_UI_ORACLE
  if (uiOraclePluginEnter(*this)) return;
#endif
  enterPluginPicker();
}

void PluginCatalogActivity::render(RenderLock&& lock) {
  CatalogActivity::render(std::move(lock));
  // The formatted title is borrowed only while painting, not between frames.
  std::string().swap(renderedTitle);
}

void PluginCatalogActivity::enterPluginPicker() {
  ResourceLock resources(*this);
  Storage.remove(BROWSE_TMP_PATH);
  const auto entries = PluginLocations::scanPlugins();
  installedPlugins = discoverPlugins(entries);
  pluginHubAvailable = PluginHubInstallActivity::isAvailable();
  showPluginHubInstallRow = !pluginHubAvailable && !SETTINGS.pluginHubPromptHidden;
  // Discovery just re-read the plugin folders; keep the event subscription
  // table in step so a plugin installed since boot starts receiving events
  // (and a removed one stops) without a restart.
  pluginevents::refreshSubscriptions(entries);
  // Disclose which device events each plugin receives (and so what reading
  // activity it can send off the device). Events precede the optional summary.
  static constexpr StrId EVENT_LABELS[] = {StrId::STR_EVENT_BOOK_OPEN, StrId::STR_EVENT_BOOK_CLOSE,
                                           StrId::STR_EVENT_READING_SESSION, StrId::STR_EVENT_DOWNLOAD,
                                           StrId::STR_EVENT_SLEEP};
  static_assert(sizeof(EVENT_LABELS) / sizeof(EVENT_LABELS[0]) == static_cast<size_t>(pluginevents::Event::COUNT));
  for (auto& plugin : installedPlugins) {
    const uint8_t mask = pluginevents::subscriptionMask(plugin.name.c_str());
    if (mask == 0) continue;
    std::string events;
    for (size_t i = 0; i < std::size(EVENT_LABELS); i++) {
      if (!(mask & (1u << i))) continue;
      if (!events.empty()) events += ", ";
      events += I18N.get(EVENT_LABELS[i]);
    }
    char line[192];
    snprintf(line, sizeof(line), tr(STR_PLUGIN_RECEIVES_EVENTS), events.c_str());
    plugin.description = plugin.description.empty() ? line : std::string(line) + ". " + plugin.description;
  }

  manifestPath.clear();
  manifest = Manifest{};
  catalogTitle = tr(STR_PLUGINS);
  token.clear();
  config.clear();
  resetBrowse();
  browseHistory.clear();
  browseCurrentUrl.clear();
  errorMessage.clear();
  session.reset();  // no TLS while only picking
  setState(State::PLUGIN_PICKER);
  for (size_t i = 0; i < installedPlugins.size(); ++i) {
    if (installedPlugins[i].name != pickerReturnName) continue;
    const int prefixRows = (showPluginHubInstallRow ? 1 : 0);
    selectIndex(prefixRows + static_cast<int>(i));
    break;
  }
  requestUpdate();
}

void PluginCatalogActivity::confirmUninstallPlugin(const int pickerIndex) {
  if (getState() != State::PLUGIN_PICKER) return;
  const int offset = (showPluginHubInstallRow ? 1 : 0);
  const int pluginIndex = pickerIndex - offset;
  if (pluginIndex < 0 || pluginIndex >= static_cast<int>(installedPlugins.size())) return;

  const PluginRef plugin = installedPlugins[pluginIndex];
  if (plugin.name.empty() || plugin.name == "." || plugin.name == ".." ||
      plugin.name.find_first_of("/\\") != std::string::npos) {
    LOG_ERR("PCAT", "Refusing unsafe plugin name: %s", plugin.name.c_str());
    return;
  }
  bool safeDir = false;
  for (const char* root : PluginLocations::ROOTS) {
    if (plugin.dir == std::string(root) + "/" + plugin.name) {
      safeDir = true;
      break;
    }
  }
  if (!safeDir) {
    LOG_ERR("PCAT", "Refusing unsafe plugin uninstall path: %s", plugin.dir.c_str());
    return;
  }

  char message[256];
  snprintf(message, sizeof(message), tr(STR_PLUGIN_UNINSTALL_CONFIRM), plugin.title.c_str());
  auto confirmation = makeUniqueNoThrow<ConfirmationActivity>(renderer, mappedInput, tr(STR_PLUGIN_UNINSTALL_TITLE),
                                                              message, tr(STR_CANCEL), tr(STR_PLUGIN_UNINSTALL));
  if (!confirmation) {
    LOG_ERR("PCAT", "OOM: plugin uninstall confirmation");
    return;
  }

  std::string returnPluginName;
  if (pluginIndex + 1 < static_cast<int>(installedPlugins.size()))
    returnPluginName = installedPlugins[pluginIndex + 1].name;
  else if (pluginIndex > 0)
    returnPluginName = installedPlugins[pluginIndex - 1].name;
  startActivityForResult(std::move(confirmation), [this, plugin, returnPluginName](const ActivityResult& result) {
    if (result.isCancelled) return;
    const bool removed = !Storage.exists(plugin.dir.c_str()) || Storage.removeDir(plugin.dir.c_str());
    if (!removed) LOG_ERR("PCAT", "Failed to recursively uninstall plugin: %s", plugin.dir.c_str());
    if (removed) {
      const std::string markerDir = noticeMarkerDir(plugin.dir);
      if (Storage.exists(markerDir.c_str()) && !Storage.removeDir(markerDir.c_str()))
        LOG_ERR("PCAT", "Failed to clear plugin notices: %s", markerDir.c_str());
      pickerReturnName = returnPluginName;
    }
    enterPluginPicker();
  });
}

void PluginCatalogActivity::enterCatalog() {
  {
    ResourceLock resources(*this);
    setState(State::CHECK_WIFI);
    resetBrowse();
    errorMessage.clear();
    statusMessage = tr(STR_CHECKING_WIFI);
    session.reset(new (std::nothrow) freeink::SecureHttpClient());
    if (session) session->setReuse(true);

    listIndexLoaded = false;
    if (!loadManifest()) {
      fail(StrId::STR_PLUGIN_MANIFEST_INVALID);
      return;
    }
  }
  const uint8_t flags =
      (manifest.isXmlList() ? XP_UI_CATALOG_XML : 0) | (manifest.hasDeviceCode() ? XP_UI_CATALOG_DEVICE_CODE : 0);
  {
    ModelLock lock(*this);
    ui.plugin_flags = flags;
  }
  requestUpdate();
  checkAndConnectWifi();
}

// Leaving the open catalog (Back at its root, or Back out of an error /
// sign-in screen): return to the plugin picker. Wi-Fi stays up so the next
// pick connects instantly; onExit tears it down when the activity ends.
void PluginCatalogActivity::exitCatalog() { enterPluginPicker(); }

void PluginCatalogActivity::resetBrowse() {
  ResourceLock resources(*this);
  items.clear();
  {
    ModelLock lock(*this);
    ui.page = 1;
    ui.plugin_flags &= ~XP_UI_CATALOG_MORE;
    ui.current_list = -1;
  }
  searchActive = false;
  searchQuery.clear();
  releaseRows();
  resetSelection();
}

// Shows the list's notice first when it has one. Declining stays on the
// picker, or leaves the catalog when this list is the only one.
void PluginCatalogActivity::openList(const int index) {
  const auto& list = manifest.browseLists[index];
  const std::string marker = noticeMarkerPath(manifestPath, list.noticeId);
  if (!list.hasNotice() || (!marker.empty() && Storage.exists(marker.c_str()))) {
    {
      ModelLock lock(*this);
      ui.current_list = index;
    }
    startBrowse();
    return;
  }
  std::string heading, message, cancel, confirm;
  if (!substituted(list.noticeTitle.empty() ? list.title : list.noticeTitle, heading) ||
      !substituted(list.noticeMessage, message) || !substituted(list.noticeCancel, cancel) ||
      !substituted(list.noticeConfirm, confirm)) {
    fail(StrId::STR_FETCH_FEED_FAILED);
    return;
  }
  auto confirmation = makeUniqueNoThrow<ConfirmationActivity>(renderer, mappedInput, heading, message, cancel, confirm);
  if (!confirmation) {
    LOG_ERR("PCAT", "OOM: browse-list notice");
    if (manifest.browseLists.size() == 1) exitCatalog();
    return;
  }
  startActivityForResult(std::move(confirmation), [this, index](const ActivityResult& result) {
    if (result.isCancelled) {
      if (manifest.browseLists.size() == 1) exitCatalog();
      return;
    }
    const std::string marker = noticeMarkerPath(manifestPath, manifest.browseLists[index].noticeId);
    if (!marker.empty()) {
      const std::string markerDir = marker.substr(0, marker.rfind('/'));
      if (!Storage.ensureDirectoryExists("/.crosspoint") || !Storage.ensureDirectoryExists(markerDir.c_str()) ||
          !Storage.writeFile(marker.c_str(), String("1")))
        LOG_ERR("PCAT", "Failed to persist browse-list notice: %s", marker.c_str());
    }
    {
      ModelLock lock(*this);
      ui.current_list = index;
    }
    startBrowse();
  });
}

bool PluginCatalogActivity::wantsListPicker() const {
  return !manifest.browseLists.empty() && !manifest.isXmlList() && ui.current_list < 0;
}

void PluginCatalogActivity::onExit() {
  items.clear();
  session.reset();  // drop browse TLS before Wi-Fi teardown
  Storage.remove(BROWSE_TMP_PATH);
  CatalogActivity::onExit();
}

void PluginCatalogActivity::startBrowse() {
  const bool needsListIndex = !manifest.browseListsUrl.empty() && !listIndexLoaded;
  const bool needsListAuth = needsListIndex || wantsListPicker();
  if (needsListAuth) {
    // Dynamic list indexes and list pickers may both use {token}/{cfg.KEY}, so
    // resolve credentials before either path. Token-less catalogs skip the gate.
    int status = 0;
    if (!authorizeRequest(status, true)) {
      if (status == REQUEST_REFUSED) {
        fail(StrId::STR_FETCH_FEED_FAILED);
      } else if (manifest.hasDeviceCode()) {
        beginAuth();  // straight to the QR/code sign-in, no interstitial
      } else {
        setState(State::NO_TOKEN);
        requestUpdate();
      }
      return;
    }
  }
  if (needsListIndex) {
    int status;
    if (!loadBrowseListIndex(status)) {
      if (status == 401 || status == 403) {
        setState(State::NO_TOKEN);
        requestUpdate();
        return;
      }
      if (status == REQUEST_REFUSED || manifest.fixedListCount == 0) {
        fail(StrId::STR_FETCH_FEED_FAILED);
        return;
      }
    }
    listIndexLoaded = true;
  }
  // Browse lists apply to JSON catalogs; XML lists navigate by folder instead.
  if (wantsListPicker()) {
    if (manifest.browseLists.size() == 1) {
      openList(0);  // a one-entry picker is just an extra click
      return;
    }
    {
      ResourceLock resources(*this);
      items.clear();
      {
        ModelLock lock(*this);
        ui.page = 1;
        ui.plugin_flags &= ~XP_UI_CATALOG_MORE;
      }
      releaseRows();
      resetSelection();
      setState(State::LIST_PICKER);
    }
    requestUpdate();
    return;
  }
  beginLoading();
  fetchPage(1);
}

void PluginCatalogActivity::performSearch(const std::string& query) {
  if (query.empty()) {
    requestUpdate();
    return;
  }
  {
    ResourceLock resources(*this);
    searchQuery = query;
    searchActive = true;
    {
      ModelLock lock(*this);
      ui.current_list = -1;
    }  // Search spans every list.
    releaseRows();
    resetSelection();
  }
  beginLoading();
  fetchPage(1);
}

bool PluginCatalogActivity::authorizeRequest(int& status, bool initial) {
  struct Context {
    PluginCatalogActivity& catalog;
    int& status;
  } context{*this, status};
  const pluginhttp::PasswordGrant grant{
      .ctx = &context,
      .session = session.get(),
      .method = manifest.authReq.method,
      .tokenPath = manifest.authTokenPath,
      .expand =
          [](void* p, pluginhttp::RequestSpec& req) {
            auto& c = *static_cast<Context*>(p);
            const auto& auth = c.catalog.manifest.authReq;
            if (c.catalog.buildRequest(req, auth.url, auth.body, auth.headers)) return true;
            c.status = REQUEST_REFUSED;
            return false;
          },
  };
  const int32_t previous = status;
  return pluginhttp::authorize({manifest.tokenFile, manifest.tokenPath, manifest.configFile, token, config},
                               manifest.hasPasswordGrant() ? &grant : nullptr, initial ? nullptr : &previous);
}

bool PluginCatalogActivity::fetchBrowseResponse() {
  int status = 0;
  if (!authorizeRequest(status, true)) {
    if (status == REQUEST_REFUSED) {
      fail(StrId::STR_FETCH_FEED_FAILED);
      return false;
    }
    setState(State::NO_TOKEN);
    requestUpdate();
    return false;
  }
  if (manifest.isXmlList()) {
    if (manifest.xmlItem.empty()) {
      fail(StrId::STR_PLUGIN_MANIFEST_INVALID);
      return false;
    }
    if (browseCurrentUrl.empty() &&
        !substituted(manifest.browseReq.url, browseCurrentUrl, nullptr, plugincatalog::MAX_REQUEST_BYTES)) {
      fail(StrId::STR_FETCH_FEED_FAILED);
      return false;
    }
  }
  const auto run = [&] {
    pluginhttp::RequestSpec req;
    if (!buildRequest(req, manifest.isXmlList() ? browseCurrentUrl : activeBrowseUrl(),
                      manifest.isXmlList() ? manifest.browseReq.body : activeBrowseBody(), manifest.browseReq.headers,
                      nullptr, activeBrowseOrigin()))
      return REQUEST_REFUSED;
    return pluginhttp::requestToFile(session.get(), req.url, manifest.browseReq.method, req.body, req.headers,
                                     BROWSE_TMP_PATH, MAX_BROWSE_RESPONSE);
  };
  status = run();
  // Rebuild templates with the refreshed token; retry only once.
  if (authorizeRequest(status)) status = run();
  if (status >= 200 && status < 300) return true;  // includes WebDAV's 207 Multi-Status
  if (status != REQUEST_REFUSED) Storage.remove(BROWSE_TMP_PATH);
  if (status == 401 || status == 403) {
    setState(State::NO_TOKEN);
    requestUpdate();
  } else {
    fail(StrId::STR_FETCH_FEED_FAILED);
  }
  return false;
}

bool PluginCatalogActivity::parseXmlList() {
  ResourceLock resources(*this);
  releaseRows();
  items.clear();
  auto append = [&](XmlListParser::RawItem& row) {
    Item item;
    item.isDir = row.isDir;
    item.url = std::move(row.field[XmlListParser::F_URL]);
    item.title = std::move(row.field[XmlListParser::F_TITLE]);
    item.author = std::move(row.field[XmlListParser::F_AUTHOR]);
    item.id = std::move(row.field[XmlListParser::F_ID]);
    if (items.size() == items.capacity()) {
      items.reserve(std::min(XmlListParser::MAX_ITEMS, std::max<size_t>(manifest.pageSize, items.capacity() * 2)));
    }
    items.push_back(std::move(item));
  };
  const std::string* const selectors[] = {&manifest.urlPath, &manifest.titlePath, &manifest.authorPath,
                                          &manifest.idPath};
  auto parser = makeUniqueNoThrow<XmlListParser>(
      manifest.xmlItem, manifest.xmlContainer, selectors,
      [](void* context, XmlListParser::RawItem& row) { (*static_cast<decltype(append)*>(context))(row); }, &append);
  if (parser) {
    XmlListParser::UrlOptions urls;
    urls.requestUrl = browseCurrentUrl;
    urls.skipSelf = manifest.xmlSkipSelf;
    urls.resolveUrls = manifest.xmlResolveUrls;
    urls.extensions = manifest.xmlExtensions;
    parser->setUrlOptions(std::move(urls));
  }
  if (!streamBrowseFile(parser.get())) {
    fail(StrId::STR_PARSE_FEED_FAILED);
    return false;
  }

  // Folders first, then files, each alphabetical — matches how file managers list.
  std::sort(items.begin(), items.end(), [](const Item& a, const Item& b) {
    if (a.isDir != b.isDir) return a.isDir;
    return strcasecmp(a.title.c_str(), b.title.c_str()) < 0;
  });
  {
    ModelLock lock(*this);
    ui.plugin_flags &= ~XP_UI_CATALOG_MORE;
  }
  return true;
}

bool PluginCatalogActivity::prevRowVisible() const {
  return getState() == State::BROWSING && !manifest.isXmlList() && ui.page > 1;
}

bool PluginCatalogActivity::nextRowVisible() const {
  return getState() == State::BROWSING && !manifest.isXmlList() && (ui.plugin_flags & XP_UI_CATALOG_MORE);
}

int PluginCatalogActivity::rowCount() const {
  if (getState() == State::PLUGIN_PICKER)
    return static_cast<int>(installedPlugins.size()) + (showPluginHubInstallRow ? 1 : 0);
  if (getState() == State::LIST_PICKER) return static_cast<int>(manifest.browseLists.size());
  if (getState() != State::BROWSING) return 0;
  return static_cast<int>(items.size()) + (prevRowVisible() ? 1 : 0) + (nextRowVisible() ? 1 : 0);
}

const std::string& PluginCatalogActivity::activeBrowseUrl() const {
  // Search overrides the list view, reusing the browse url when unspecified.
  if (searchActive) return pick(manifest.searchUrl, manifest.browseReq.url);
  if (ui.current_list < 0 || ui.current_list >= static_cast<int>(manifest.browseLists.size()))
    return manifest.browseReq.url;
  return pick(manifest.browseLists[ui.current_list].url, manifest.browseReq.url);
}

std::string_view PluginCatalogActivity::activeBrowseOrigin() const {
  if (searchActive || ui.current_list < 0 || static_cast<size_t>(ui.current_list) < manifest.fixedListCount ||
      static_cast<size_t>(ui.current_list) >= manifest.browseLists.size())
    return {};
  return UrlUtils::isServerPath(manifest.browseLists[ui.current_list].url) ? std::string_view(manifest.listOrigin)
                                                                           : std::string_view{};
}

const std::string& PluginCatalogActivity::activeBrowseBody() const {
  if (searchActive) return pick(manifest.searchBody, manifest.browseReq.body);
  if (ui.current_list < 0 || ui.current_list >= static_cast<int>(manifest.browseLists.size()))
    return manifest.browseReq.body;
  return pick(manifest.browseLists[ui.current_list].body, manifest.browseReq.body);
}

plugincatalogpaging::Paging PluginCatalogActivity::browsePaging() const {
  return plugincatalogpaging::pagingOf(activeBrowseUrl(), activeBrowseBody(), manifest.browseReq.headers,
                                       activeBrowseOrigin());
}

void PluginCatalogActivity::fetchPage(const int newPage) {
  if (!manifest.isXmlList()) {
    ModelLock lock(*this);
    ui.page = newPage;
  }
  if (!fetchBrowseResponse() || !parseBrowseResponse()) return;
  resetSelection();
  setState(State::BROWSING);
  requestUpdate();
}

// Static version-tracked feeds can put Update entries before all other rows,
// even when an update occurs on a later page. Stream the existing SD response
// three times: count eligible updates, select only this page's source row
// indexes, then decode its complete items. Peak row storage stays <= 16.
bool PluginCatalogActivity::parseUpdateFirstBrowseResponse(const size_t pageOffset) {
  const std::string unused;
  // The six parser slots also carry compatibility metadata during ranking.
  const std::string* const rankingFields[] = {&manifest.titlePath,   &manifest.compatFamilyPath,
                                              &manifest.idPath,      &manifest.compatRequiresPath,
                                              &manifest.versionPath, &manifest.compatApiMinPath};
  const auto eligible = [this](const JsonListParser::Row& row) {
    return !row.field[JsonListParser::F_TITLE].empty() &&
           (!manifest.filtersCompatibility() ||
            catalogEntryCompatible(row.field[JsonListParser::F_AUTHOR], row.field[JsonListParser::F_BASE],
                                   row.field[JsonListParser::F_URL]));
  };

  size_t eligibleCount = 0;
  size_t updateCount = 0;
  auto count = [&](JsonListParser::Row& row) {
    if (!eligible(row)) return;
    ++eligibleCount;
    if (catalogItemHasUpdate(row.field[JsonListParser::F_ID], row.field[JsonListParser::F_VERSION])) ++updateCount;
  };
  {
    auto parser = makeUniqueNoThrow<JsonListParser>(
        manifest.itemsPath, rankingFields, unused,
        [](void* context, JsonListParser::Row& row) { (*static_cast<decltype(count)*>(context))(row); }, &count);
    if (!streamBrowseFile(parser.get())) {
      fail(StrId::STR_PARSE_FEED_FAILED);
      return false;
    }
  }

  releaseRows();
  items.clear();
  const size_t visibleCount =
      pageOffset < eligibleCount ? std::min<size_t>(manifest.pageSize, eligibleCount - pageOffset) : 0;
  if (!visibleCount) {
    {
      ModelLock lock(*this);
      ui.plugin_flags = (ui.plugin_flags & ~XP_UI_CATALOG_MORE) | ((false) ? XP_UI_CATALOG_MORE : 0);
    }
    return true;
  }

  struct RankedRow {
    size_t sourceIndex;
    size_t displayIndex;
  };
  RankedRow chosen[MAX_PAGE_SIZE] = {};
  bool usedSlots[MAX_PAGE_SIZE] = {};
  bool inconsistentRanking = false;
  size_t chosenCount = 0;
  size_t sourceIndex = 0;
  size_t seenUpdates = 0;
  size_t seenOthers = 0;
  auto choose = [&](JsonListParser::Row& row) {
    const size_t thisRow = sourceIndex++;
    if (!eligible(row)) return;
    const bool update = catalogItemHasUpdate(row.field[JsonListParser::F_ID], row.field[JsonListParser::F_VERSION]);
    const size_t rank = update ? seenUpdates++ : updateCount + seenOthers++;
    if (rank >= pageOffset && rank - pageOffset < visibleCount) {
      const size_t slot = rank - pageOffset;
      if (chosenCount >= visibleCount || usedSlots[slot]) {
        inconsistentRanking = true;
        return;
      }
      usedSlots[slot] = true;
      chosen[chosenCount++] = {thisRow, slot};
    }
  };
  {
    auto parser = makeUniqueNoThrow<JsonListParser>(
        manifest.itemsPath, rankingFields, unused,
        [](void* context, JsonListParser::Row& row) { (*static_cast<decltype(choose)*>(context))(row); }, &choose);
    if (!streamBrowseFile(parser.get()) || inconsistentRanking || chosenCount != visibleCount ||
        seenUpdates + seenOthers != eligibleCount) {
      fail(StrId::STR_PARSE_FEED_FAILED);
      return false;
    }
  }

  // The selected source indexes are in feed order; the display indexes place
  // updates first while retaining the original order within each group.
  items.resize(visibleCount);
  size_t parsedIndex = 0;
  size_t chosenIndex = 0;
  auto append = [&](JsonListParser::Row& row) {
    const size_t thisRow = parsedIndex++;
    if (chosenIndex >= chosenCount || chosen[chosenIndex].sourceIndex != thisRow) return;
    Item& item = items[chosen[chosenIndex++].displayIndex];
    item.title = std::move(row.field[JsonListParser::F_TITLE]);
    item.author = std::move(row.field[JsonListParser::F_AUTHOR]);
    item.id = std::move(row.field[JsonListParser::F_ID]);
    item.url = std::move(row.field[JsonListParser::F_URL]);
    item.version = std::move(row.field[JsonListParser::F_VERSION]);
    item.base = std::move(row.field[JsonListParser::F_BASE]);
    item.files = std::move(row.files);
  };
  const std::string* const itemFields[] = {&manifest.titlePath, &manifest.authorPath,  &manifest.idPath,
                                           &manifest.urlPath,   &manifest.versionPath, &manifest.bundleBasePath};
  {
    auto parser = makeUniqueNoThrow<JsonListParser>(
        manifest.itemsPath, itemFields, manifest.bundleFilesPath,
        [](void* context, JsonListParser::Row& row) { (*static_cast<decltype(append)*>(context))(row); }, &append);
    if (!streamBrowseFile(parser.get()) || chosenIndex != chosenCount) {
      fail(StrId::STR_PARSE_FEED_FAILED);
      return false;
    }
  }
  {
    ModelLock lock(*this);
    ui.plugin_flags = (ui.plugin_flags & ~XP_UI_CATALOG_MORE) |
                      ((eligibleCount > pageOffset + visibleCount) ? XP_UI_CATALOG_MORE : 0);
  }
  computeInstallStatus();
  return true;
}

bool PluginCatalogActivity::parseBrowseResponse() {
  ResourceLock resources(*this);
  if (manifest.isXmlList()) return parseXmlList();

  const auto paging = browsePaging();
  const bool localPaging = paging == plugincatalogpaging::Paging::Static;
  const size_t pageOffset =
      localPaging ? static_cast<size_t>(std::max<int32_t>(0, ui.page - 1)) * static_cast<size_t>(manifest.pageSize) : 0;

  if (localPaging && manifest.tracksInstalls()) return parseUpdateFirstBrowseResponse(pageOffset);

  // Static catalogs paginate *compatible* entries rather than raw entries,
  // so incompatible plugins cannot create empty or misleading pages.
  std::vector<int> compatibleRows;
  bool rawHasMore = false;
  if (manifest.filtersCompatibility()) {
    compatibleRows.reserve(manifest.pageSize);
    int rowIndex = 0;
    plugincatalogpaging::PageWindow compatibleWindow(pageOffset, manifest.pageSize);
    const std::string unused;
    auto selectCompatible = [&](const JsonListParser::Row& row) {
      const int thisRow = rowIndex++;
      const bool shown =
          !row.field[JsonListParser::F_TITLE].empty() &&
          catalogEntryCompatible(row.field[COMPAT_FAMILY], row.field[COMPAT_API_MIN], row.field[COMPAT_REQUIRES]);
      if (compatibleWindow.take(plugincatalogpaging::countsTowardPage(paging, shown)) && shown) {
        compatibleRows.push_back(thisRow);
      }
    };
    const std::string* compatibilityFields[JsonListParser::F_COUNT] = {};
    for (auto& field : compatibilityFields) field = &unused;
    compatibilityFields[JsonListParser::F_TITLE] = &manifest.titlePath;
    compatibilityFields[COMPAT_FAMILY] = &manifest.compatFamilyPath;
    compatibilityFields[COMPAT_API_MIN] = &manifest.compatApiMinPath;
    compatibilityFields[COMPAT_REQUIRES] = &manifest.compatRequiresPath;
    auto compatibilityParser = makeUniqueNoThrow<JsonListParser>(
        manifest.itemsPath, compatibilityFields, unused,
        [](void* context, JsonListParser::Row& row) { (*static_cast<decltype(selectCompatible)*>(context))(row); },
        &selectCompatible);
    if (!streamBrowseFile(compatibilityParser.get())) {
      fail(StrId::STR_PARSE_FEED_FAILED);
      return false;
    }
    rawHasMore = compatibleWindow.hasMore(paging);
  }

  releaseRows();
  items.clear();
  items.reserve(manifest.pageSize + 1);
  int rowIndex = 0;
  size_t compatibleIndex = 0;
  plugincatalogpaging::PageWindow visibleWindow(pageOffset, manifest.pageSize);
  auto append = [&](JsonListParser::Row& row) {
    const int thisRow = rowIndex++;
    if (manifest.filtersCompatibility()) {
      if (compatibleIndex >= compatibleRows.size() || compatibleRows[compatibleIndex] != thisRow) return;
      compatibleIndex++;
    } else if (!visibleWindow.take(
                   plugincatalogpaging::countsTowardPage(paging, !row.field[JsonListParser::F_TITLE].empty()))) {
      return;
    }
    if (row.field[JsonListParser::F_TITLE].empty()) return;
    Item item;
    item.title = std::move(row.field[JsonListParser::F_TITLE]);
    item.author = std::move(row.field[JsonListParser::F_AUTHOR]);
    item.id = std::move(row.field[JsonListParser::F_ID]);
    item.url = std::move(row.field[JsonListParser::F_URL]);
    item.version = std::move(row.field[JsonListParser::F_VERSION]);
    item.base = std::move(row.field[JsonListParser::F_BASE]);
    item.files = std::move(row.files);
    items.push_back(std::move(item));
  };
  // Streamed straight from the SD temp file: neither the raw response nor a
  // parsed document occupies DRAM, only the rows kept.
  const std::string* const fields[] = {&manifest.titlePath, &manifest.authorPath,  &manifest.idPath,
                                       &manifest.urlPath,   &manifest.versionPath, &manifest.bundleBasePath};
  auto parser = makeUniqueNoThrow<JsonListParser>(
      manifest.itemsPath, fields, manifest.bundleFilesPath,
      [](void* context, JsonListParser::Row& row) { (*static_cast<decltype(append)*>(context))(row); }, &append);
  if (!streamBrowseFile(parser.get())) {
    fail(StrId::STR_PARSE_FEED_FAILED);
    return false;
  }
  const bool more = manifest.filtersCompatibility() ? rawHasMore : visibleWindow.hasMore(paging);
  {
    ModelLock lock(*this);
    ui.plugin_flags = (ui.plugin_flags & ~XP_UI_CATALOG_MORE) | (more ? XP_UI_CATALOG_MORE : 0);
  }
  computeInstallStatus();
  return true;
}

// Badge each item by comparing its catalog version to the installed copy's
// manifest (located by folder id across the plugin roots). Only a newer
// catalog version is an update, so an older catalog never offers a downgrade.
// Runs once per page.
void PluginCatalogActivity::computeInstallStatus() {
  ResourceLock resources(*this);
  if (!manifest.tracksInstalls()) return;
  for (auto& item : items) {
    item.status.clear();
    if (item.id.empty()) continue;
    // Locate the install across every plugin root (not just one), matching
    // the discovery the rest of the firmware uses.
    const std::string dir = PluginLocations::findPluginDir(item.id.c_str());
    std::string raw;
    if (dir.empty() || !Storage.readFileToString("PCAT", dir + "/manifest.json", MAX_MANIFEST_SIZE, raw)) {
      // Not installed: show the available version so the row is not blank.
      if (!item.version.empty()) item.status = "v" + item.version;
      continue;
    }
    pluginhttp::Value doc;
    std::string installed;
    if (doc.parse(raw)) {
      installed = doc["version"].text();
    }
    item.status =
        PluginLocations::isNewerVersion(item.version, installed) ? tr(STR_UPDATE_AVAILABLE) : tr(STR_INSTALLED);
  }
}

void PluginCatalogActivity::beginAuth() {
  beginLoading();

  String response;
  int status;
  {
    pluginhttp::RequestSpec req;
    req.method = manifest.authReq.method;
    if (!buildRequest(req, manifest.authReq.url, manifest.authReq.body, manifest.authReq.headers)) {
      fail(StrId::STR_FETCH_FEED_FAILED);
      return;
    }
    status = apiRequest(req, response);
  }
  pluginhttp::Value doc;
  if (status < 200 || status >= 300 || !doc.parse({response.c_str(), response.length()})) {
    fail(StrId::STR_PLUGIN_AUTH_FAILED);
    return;
  }
  const pluginhttp::Value root = doc;
  ResourceLock resources(*this);
  authUserCode = variantToString(resolvePath(root, manifest.authCodePath));
  authVerifyUrl = variantToString(resolvePath(root, manifest.authVerifyPath));
  authDeviceCode = variantToString(resolvePath(root, manifest.authDeviceCodePath));
  const long interval = resolvePath(root, manifest.authIntervalPath).integer(5L);
  const long expires = resolvePath(root, manifest.authExpiresPath).integer(900L);
  if (authUserCode.empty() || authDeviceCode.empty()) {
    fail(StrId::STR_PLUGIN_AUTH_FAILED);
    return;
  }
  authIntervalMs = (interval < 3 ? 3 : interval) * 1000UL;
  authDeadlineMs = millis() + (expires < 60 ? 60 : expires) * 1000UL;
  const auto nextPoll = millis() + authIntervalMs;
  {
    ModelLock lock(*this);
    ui.auth_next_poll_ms = nextPoll;
  }
  setState(State::AUTH);
  requestUpdate();
}

void PluginCatalogActivity::pollAuth() {
  // Checked before polling so an expired code fails even while every poll
  // hits a transport error (offline).
  if (static_cast<long>(millis() - authDeadlineMs) >= 0) {
    fail(StrId::STR_PLUGIN_AUTH_FAILED);
    return;
  }
  const auto nextPoll = millis() + authIntervalMs;
  {
    ModelLock lock(*this);
    ui.auth_next_poll_ms = nextPoll;
  }

  pluginhttp::RequestSpec req;
  req.method = manifest.pollReq.method;
  if (!buildRequest(req, manifest.pollReq.url, manifest.pollReq.body, manifest.pollReq.headers, nullptr, {}, true)) {
    fail(StrId::STR_FETCH_FEED_FAILED);
    return;
  }
  String response;
  const int status = apiRequest(req, response);
  if (status < 0) return;  // transient transport failure: keep polling

  pluginhttp::Value doc;
  if (doc.parse({response.c_str(), response.length()})) {
    const pluginhttp::Value root = doc;
    const std::string newToken = variantToString(resolvePath(root, manifest.authTokenPath));
    if (!newToken.empty()) {
      if (!saveToken(newToken)) {
        fail(StrId::STR_PLUGIN_AUTH_FAILED);
        return;
      }
      startBrowse();
      return;
    }
    const std::string code = variantToString(resolvePath(root, manifest.authErrorPath));
    if (code == "slow_down") {
      authIntervalMs += 5000;
    } else if (code == "expired_token" || code == "access_denied") {
      fail(StrId::STR_PLUGIN_AUTH_FAILED);
      return;
    }
    // authorization_pending (or anything unrecognized): keep polling
  }
}

void PluginCatalogActivity::downloadItem(const int itemIndex) {
  // Own only the selected item's metadata while TLS needs the catalog's heap.
  Item item;
  {
    ResourceLock lock(*this);
    item = std::move(items[itemIndex]);
    beginDownload(item.title);
    releaseRows();
    std::vector<Item>().swap(items);
  }
  requestUpdateAndWait();
  downloadFailure.clear();
  const auto result = manifest.isBundle() && !item.files.empty() ? downloadBundle(item) : downloadBook(item);
  session.reset();
  const std::string selectedId = std::move(item.id);
  item = {};
  // Reuse the SD response without another network request or resetting navigation.
  if (!parseBrowseResponse()) return;
  // An updated plugin can move down the list. Reselect only when its ID
  // identifies exactly one row on this page; otherwise retain the highlight.
  if (result == HttpDownloader::OK && !selectedId.empty()) {
    size_t matchCount = 0;
    size_t matchIndex = 0;
    for (size_t i = 0; i < items.size(); ++i) {
      if (items[i].id != selectedId) continue;
      ++matchCount;
      matchIndex = i;
      if (matchCount > 1) break;
    }
    if (matchCount == 1) selectIndex(static_cast<int>(matchIndex) + (prevRowVisible() ? 1 : 0));
  }
  session = makeUniqueNoThrow<freeink::SecureHttpClient>();
  if (!session) LOG_ERR("PCAT", "OOM: browse client; using per-request connections");
  finishDownload(result, downloadFailure);
}

// The file GET's answer, when the server sent an error status. Its body is
// discarded by the transport, so only the status is known.
void PluginCatalogActivity::noteFileFailure() {
  if (lastDownloadStatus > 0 && (lastDownloadStatus < 200 || lastDownloadStatus >= 300)) {
    downloadFailure = httpStatusDetail(lastDownloadStatus);
  }
}

void PluginCatalogActivity::downloadFinished(const bool cancelled) {
  setState(cancelled ? State::BROWSING : State::DONE);
  requestUpdate();
}

HttpDownloader::DownloadError PluginCatalogActivity::downloadBundle(const Item& item) {
  session.reset();
  std::string subdir;
  if (!substituted(manifest.bundleSubdir, subdir, &item)) return HttpDownloader::HTTP_ERROR;
  // Reject traversal, the current-directory alias, and ambiguous backslash separators.
  if (subdir.empty() || subdir == "." || subdir.find("..") != std::string::npos ||
      subdir.find('\\') != std::string::npos || subdir.front() == '/') {
    return HttpDownloader::FILE_ERROR;
  }
  std::string root = downloadDir();
  while (!root.empty() && root.back() == '/') root.pop_back();
  std::string dir;
  if (PluginLocations::shouldReuseInstalledBundleDir(root, subdir)) {
    dir = PluginLocations::findPluginDir(subdir.c_str());
  }
  if (dir.empty()) {
    dir = root;
    dir += '/';
    dir += subdir;
  }
  plugincatalog::Template literal;
  const bool separator = !item.base.empty() && item.base.back() != '/';
  const auto relative = [](std::string_view path) {
    const auto first = path.find_first_not_of('/');
    return first == path.npos ? std::string_view{} : path.substr(first);
  };
  if (Storage.exists(dir.c_str())) {
    HalFile target = Storage.open(dir.c_str());
    if (!target || !target.isDirectory()) {
      LOG_ERR("PCAT", "bundle target is not a directory: %s", dir.c_str());
      return HttpDownloader::FILE_ERROR;
    }
  } else if (!Storage.mkdir(dir.c_str())) {
    LOG_ERR("PCAT", "bundle mkdir failed: %s", dir.c_str());
    return HttpDownloader::FILE_ERROR;
  }
  const size_t total = item.files.size();
  // Every file downloads to <dest>.new first and replaces <dest> only once the
  // whole bundle has arrived, so a failed or cancelled update leaves the
  // installed plugin/theme as it was (a half-installed folder would show up
  // broken in the next discovery scan).
  std::vector<std::string> staged;  // final destinations with a complete .new
  staged.reserve(total);
  bool complete = false;
  ScopedCleanup rollback{[&] {
    if (complete) return;
    for (const auto& path : staged) Storage.remove((path + ".new").c_str());
    Storage.rmdir(dir.c_str());  // only succeeds when the folder is empty (a fresh install)
  }};
  for (size_t i = 0; i < total; i++) {
    const auto rel = relative(item.files[i]);
    size_t remaining = plugincatalog::MAX_REQUEST_BYTES - separator;
    if (!literal.expand({}, item.base, true, remaining) || !literal.expand({}, rel, true, remaining))
      return HttpDownloader::REQUEST_TOO_LARGE;
    std::string dest = dir + "/";
    dest.append(rel);
    if (rel.empty() || !protectedpaths::isPluginPath(dest)) {
      // A manifest listing traversal or credential-store entries is hostile
      // or broken either way; abort rather than install a bundle with holes.
      LOG_ERR("PCAT", "unsafe bundle entry rejected: %s", item.files[i].c_str());
      return HttpDownloader::FILE_ERROR;
    }
    // Create any intermediate folders for nested files ("assets/icon.bin").
    const size_t slash = dest.find_last_of('/');
    if (slash != std::string::npos) {
      const std::string parent = dest.substr(0, slash);
      if (!Storage.exists(parent.c_str())) Storage.mkdir(parent.c_str());
    }
    size_t space = plugincatalog::MAX_REQUEST_BYTES - remaining;
    std::string url;
    url.reserve(space);
    literal.expand({}, item.base, true, space, &url);
    if (separator) url += '/';
    literal.expand({}, rel, true, space, &url);
    const auto result = downloadFile(url, dest + ".new");
    if (result != HttpDownloader::OK) {
      noteFileFailure();
      return result;
    }
    staged.push_back(dest);
  }
  // ponytail: a failed swap mid-loop leaves a mixed old/new bundle; a
  // directory-level swap would close that, at the cost of copying the tree.
  const auto failed = std::find_if(staged.begin(), staged.end(), [&](const auto& path) {
    return !Storage.replaceFile((path + ".new").c_str(), path.c_str());
  });
  if (failed != staged.end()) {
    LOG_ERR("PCAT", "bundle swap failed: %s", failed->c_str());
    for (auto it = failed; it != staged.end(); ++it) Storage.remove((*it + ".new").c_str());
    complete = true;  // Already-swapped files stay.
    return HttpDownloader::FILE_ERROR;
  }
  complete = true;
  emitBookDownloaded(manifestPath, staged.empty() ? "" : staged.front(), item.title);
  // Bundles are how plugins install (plugin-store); pick up any new event
  // subscriptions without a restart. Cheap: a few small manifest reads.
  pluginevents::refreshSubscriptions();
  return HttpDownloader::OK;
}

HttpDownloader::DownloadError PluginCatalogActivity::downloadBook(const Item& item) {
  std::string dest;
  {
    // Resolve the file URL: either the template itself, or one API hop away.
    pluginhttp::RequestSpec file;
    DownloadCredentials credentials;
    const pluginhttp::Headers none;
    bool sendHeaders = true;
    int status = 0;
    const auto prepare = [&](std::string_view url, std::string_view prefix, bool literal) {
      return buildRequest(file, url, "", sendHeaders ? manifest.downloadReq.headers : none, &item, prefix, false,
                          literal, &credentials);
    };
    if (manifest.dlUrlPath.empty()) {
      session.reset();
      if (!prepare(manifest.downloadReq.url, {}, false)) return HttpDownloader::REQUEST_TOO_LARGE;
    } else {
      pluginhttp::Value doc;
      std::string apiUrl;
      String response;
      const auto resolve = [&] {
        pluginhttp::RequestSpec req;
        if (!buildRequest(req, manifest.downloadReq.url, manifest.downloadReq.body, manifest.downloadReq.headers,
                          &item))
          return REQUEST_REFUSED;
        const int code = pluginhttp::request(session.get(), req.url, manifest.downloadReq.method, req.body, req.headers,
                                             response, MAX_API_RESPONSE);
        if (code >= 200 && code < 300) {
          session.reset();
          if (!doc.parse({response.c_str(), response.length()})) return -1;
          apiUrl = std::move(req.url);
        }
        return code;
      };
      status = resolve();
      if (authorizeRequest(status)) status = resolve();
      if (status == REQUEST_REFUSED) return HttpDownloader::REQUEST_TOO_LARGE;
      if (status < 200 || status >= 300) {
        if (status > 0) downloadFailure = httpFailureDetail(status, response);
        return HttpDownloader::HTTP_ERROR;
      }
      const auto value = resolvePath(doc, manifest.dlUrlPath);
      std::string decoded;
      const std::string_view returned = value.stringView(decoded);
      const auto origin = UrlUtils::origin(apiUrl);
      sendHeaders = UrlUtils::isServerPath(returned) && !origin.empty();
      if (!prepare(returned, sendHeaders ? origin : std::string_view{}, true)) return HttpDownloader::REQUEST_TOO_LARGE;
    }
    if (file.url.empty()) return HttpDownloader::FILE_ERROR;

    dest = downloadDir();
    if (!dest.empty() && !Storage.exists(dest.c_str()) && !Storage.mkdir(dest.c_str())) {
      LOG_ERR("PCAT", "mkdir failed for %s, using SD root", dest.c_str());
      std::string().swap(dest);
    }
    {
      std::string filename;
      if (!substituted(manifest.filenameTpl, filename, &item)) return HttpDownloader::FILE_ERROR;
      filename = StringUtils::sanitizeFilenamePreservingExtension(filename);
      if (filename.empty() || filename.find("..") != std::string::npos || filename.find('/') != std::string::npos)
        return HttpDownloader::FILE_ERROR;
      dest.reserve(dest.size() + 1 + filename.size());
      dest += '/';
      dest += filename;
    }
    if (!protectedpaths::isPluginPath(dest)) return HttpDownloader::FILE_ERROR;
    const auto fetch = [&] {
      const std::string escaped = pluginhttp::escapeUrl(file.url);
      return downloadFile(escaped.empty() ? file.url : escaped, dest, credentials.user, credentials.password,
                          file.headers);
    };
    auto result = fetch();
    if (result == HttpDownloader::UNAUTHORIZED && sendHeaders && manifest.hasPasswordGrant()) {
      {
        std::string frozen = std::move(file.url);
        pluginhttp::Headers().swap(file.headers);
        std::string().swap(credentials.user);
        std::string().swap(credentials.password);
        status = lastDownloadStatus;
        if (!authorizeRequest(status)) return status == REQUEST_REFUSED ? HttpDownloader::REQUEST_TOO_LARGE : result;
        if (!prepare(frozen, {}, true)) return HttpDownloader::REQUEST_TOO_LARGE;
      }
      result = fetch();
    }
    if (result != HttpDownloader::OK) {
      noteFileFailure();
      return result;
    }
  }
  clearBookCache(dest);
  if (library::isLibraryBookFile(dest)) library::markLibraryIndexDirty();
  if (!manifest.sidecarPath.empty() && !manifest.sidecarBody.empty()) {
    const std::string md5 = md5Hex(dest);
    std::string path, body;
    if (!substituted(manifest.sidecarPath, path, &item, plugincatalog::MAX_REQUEST_BYTES, md5, dest) ||
        !protectedpaths::isPluginPath(path) ||
        !substituted(manifest.sidecarBody, body, &item, plugincatalog::MAX_REQUEST_BYTES, md5, dest) ||
        !pluginhttp::saveTextFile(path.c_str(), body.c_str()))
      LOG_ERR("PCAT", "Sidecar write failed: %s", path.c_str());
  }

  emitBookDownloaded(manifestPath, dest, item.title);
  return HttpDownloader::OK;
}

void PluginCatalogActivity::catalogEffect(const XpUiEffect& effect) {
  switch (effect.kind) {
    case XP_UI_CATALOG_COMPLETE:
      computeInstallStatus();
      releaseRows();
      setState(State::BROWSING);
      requestUpdate();
      break;
    case XP_UI_CATALOG_POLL_AUTH:
      pollAuth();
      break;
    case XP_UI_CATALOG_UNINSTALL:
      confirmUninstallPlugin(effect.value);
      break;
    case XP_UI_CATALOG_HUB_OPTION:
      if (effect.value == 0) {
        auto installer = makeUniqueNoThrow<PluginHubInstallActivity>(renderer, mappedInput, false);
        if (!installer) {
          LOG_ERR("PCAT", "OOM: Plugin Hub installer");
          return;
        }
        startActivityForResult(std::move(installer), [this](const ActivityResult& result) {
          const bool ignoreBack = result.isCancelled && mappedInput.isPressed(MappedInputManager::Button::Back);
          {
            ModelLock lock(*this);
            ui.ignore_back = ignoreBack;
          }
          enterPluginPicker();
        });
      } else if (effect.value == 1) {
        SETTINGS.pluginHubPromptHidden = 1;
        SETTINGS.saveToFile();
        enterPluginPicker();
      }
      requestUpdate();
      break;
    default:
      CatalogActivity::catalogEffect(effect);
      break;
  }
}

void PluginCatalogActivity::retryBrowse() {
  if (getState() == State::NO_TOKEN && manifest.hasDeviceCode()) {
    beginAuth();
  } else if ((!manifest.browseListsUrl.empty() && !listIndexLoaded) || wantsListPicker()) {
    startBrowse();
  } else {
    beginLoading();
    fetchPage(ui.page);
  }
}

// Back on the picker leaves the activity; the base routes it here via
// handleButtons. The catalog states route their Back through exitCatalog()
// instead, landing back on the picker.
void PluginCatalogActivity::onBackButton() {
  if (getState() == State::ERROR || getState() == State::CHECK_WIFI || getState() == State::LOADING ||
      getState() == State::NO_TOKEN) {
    exitCatalog();
    return;
  }
  if (getState() == State::PLUGIN_PICKER) {
    if (rootMode) {
      onGoHome();  // home launch replaced the home screen (root)
    } else {
      finish();  // Settings launch pushed us
    }
    return;
  }
  if (searchActive) {
    // Leave the results and return to the pre-search view (picker or page 1).
    {
      ResourceLock resources(*this);
      searchActive = false;
      searchQuery.clear();
      if (manifest.browseLists.size() == 1) {
        ModelLock lock(*this);
        ui.current_list = 0;
      }  // Its notice was already accepted.
    }
    startBrowse();
    return;
  }
  if (manifest.isXmlList() && !browseHistory.empty()) {
    browseCurrentUrl = browseHistory.back();
    browseHistory.pop_back();
    beginLoading();
    fetchPage(ui.page);
  } else if (getState() == State::BROWSING && ui.current_list >= 0 && manifest.browseLists.size() > 1) {
    // Browsing a picked list: Back returns to the list picker, not out.
    {
      ModelLock lock(*this);
      ui.current_list = -1;
    }
    startBrowse();
  } else {
    exitCatalog();
  }
}

void PluginCatalogActivity::activateIndex(const int index) {
  if (getState() == State::PLUGIN_PICKER) {
    if (index < 0 || index >= rowCount()) return;
    if (showPluginHubInstallRow && index == 0) {
      ResourceLock resources(*this);
      {
        ModelLock lock(*this);
        ui.popup = 1;
      }
      closeRouting();
      requestUpdate();
      return;
    }
    const int syntheticHubRows = showPluginHubInstallRow ? 1 : 0;
    const PluginRef& plugin = installedPlugins[index - syntheticHubRows];
    const auto action = PluginLocations::pickerAction(plugin.deviceKind, !plugin.readmePath.empty());
    if (action == PluginLocations::PickerAction::Readme) {
      // A plain paged text view, not the book reader: viewing instructions must
      // not touch the last-read book, recents, progress, or reader events.
      // Capped: a README is setup notes, not a book, and lives in RAM here.
      static constexpr size_t MAX_README_BYTES = 16 * 1024;
      std::string text;
      if (!Storage.readFileToString("PCAT", plugin.readmePath, MAX_README_BYTES, text)) {
        LOG_ERR("PCAT", "README unreadable, empty, or over %u bytes: %s", static_cast<unsigned>(MAX_README_BYTES),
                plugin.readmePath.c_str());
        return;
      }
      XpDefinitionNativeTransfer transfer{};
      transfer.title = &plugin.title;
      transfer.text.move = &text;
      transfer.kind = XpDefinitionNativeTransfer::TextKind::Move;
      if (!xp_app_definition_open_native(&transfer)) {
        LOG_ERR("PCAT", "OOM: README viewer");
        return;
      }
      resultHandler = [](const ActivityResult&) {};
      return;
    }
    if (action != PluginLocations::PickerAction::Catalog) return;
    {
      ResourceLock resources(*this);
      pickerReturnName = plugin.name;
      manifestPath = plugin.manifestPath;
      catalogTitle = plugin.title;
    }
    enterCatalog();
    return;
  }
  if (getState() == State::LIST_PICKER) {
    if (index < 0 || index >= static_cast<int>(manifest.browseLists.size())) return;
    openList(index);
    return;
  }
  // The pager rows bracket the items: "Previous page" ahead of them past
  // page 1, "Next page" after them while more pages exist.
  int itemIndex;
  bool paging;
  {
    ResourceLock resources(*this);
    {
      ModelLock lock(*this);
      itemIndex = xp_ui_catalog_item(&ui, index, items.size());
    }
    paging = itemIndex == -1 || (nextRowVisible() && itemIndex == static_cast<int>(items.size()));
    if (paging) beginLoading();
  }
  if (paging) {
    fetchPage(ui.page);
    return;
  }
  activateItem(itemIndex);
}

void PluginCatalogActivity::activateItem(const int itemIndex) {
  if (itemIndex < 0 || itemIndex >= static_cast<int>(items.size())) return;
  const Item& item = items[itemIndex];
  if (manifest.isXmlList() && item.isDir) {
    browseHistory.push_back(browseCurrentUrl);
    browseCurrentUrl = item.url;
    beginLoading();
    fetchPage(ui.page);
    return;
  }
  if (!manifest.isXmlList() && manifest.hasItemDetails()) {
    showItemDetails(itemIndex);
    return;
  }
  downloadItem(itemIndex);
}

bool PluginCatalogActivity::loadItemDetails(const int itemIndex, ItemDetails& details) {
  if (itemIndex < 0 || itemIndex >= static_cast<int>(items.size())) return false;
  const Item& target = items[itemIndex];
  // Rows are matched by id, or by title+version when the catalog has no ids.
  const auto isTarget = [&target](const JsonListParser::Row& row) {
    if (!target.id.empty()) return row.field[JsonListParser::F_ID] == target.id;
    return row.field[JsonListParser::F_TITLE] == target.title &&
           (target.version.empty() || row.field[JsonListParser::F_VERSION] == target.version);
  };
  const std::string unused;
  // Every pass keys rows on title/id/version and reads three more fields.
  const auto streamFor = [&](auto& capture, const std::string* author, const std::string* extraUrl,
                             const std::string* extraBase) {
    const std::string* fields[JsonListParser::F_COUNT] = {};
    fields[JsonListParser::F_TITLE] = &manifest.titlePath;
    fields[JsonListParser::F_AUTHOR] = author;
    fields[JsonListParser::F_ID] = &manifest.idPath;
    fields[JsonListParser::F_URL] = extraUrl;
    fields[JsonListParser::F_VERSION] = &manifest.versionPath;
    fields[JsonListParser::F_BASE] = extraBase;
    auto parser = makeUniqueNoThrow<JsonListParser>(
        manifest.itemsPath, fields, unused,
        [](void* context, JsonListParser::Row& row) {
          (*static_cast<std::remove_reference_t<decltype(capture)>*>(context))(row);
        },
        &capture);
    return streamBrowseFile(parser.get());
  };

  bool found = false;
  auto captureMetadata = [&](JsonListParser::Row& row) {
    if (found || !isTarget(row)) return;
    details.author = std::move(row.field[JsonListParser::F_AUTHOR]);
    details.description = std::move(row.field[DETAIL_DESCRIPTION]);
    details.repository = std::move(row.field[DETAIL_REPOSITORY]);
    found = true;
  };
  const bool metadataFound =
      streamFor(captureMetadata, &manifest.detailAuthorPath, &manifest.descriptionPath, &manifest.repositoryPath) &&
      found;
  if (manifest.detailsUrlPath.empty()) return metadataFound;

  bool pageFound = false;
  auto capturePage = [&](JsonListParser::Row& row) {
    if (pageFound || !isTarget(row)) return;
    details.detailsUrl = std::move(row.field[DETAIL_PAGE_URL]);
    details.detailsFormat = std::move(row.field[DETAIL_PAGE_FORMAT]);
    pageFound = true;
  };
  return (streamFor(capturePage, &unused, &manifest.detailsUrlPath, &manifest.detailsFormatPath) && pageFound) ||
         metadataFound;
}

[[gnu::noinline]] void PluginCatalogActivity::showItemDetails(const int itemIndex) {
  if (itemIndex < 0 || itemIndex >= static_cast<int>(items.size())) return;
  const Item& item = items[itemIndex];

  ItemDetails details;
  loadItemDetails(itemIndex, details);

  DetailsSpec spec;
  spec.header = catalogTitle;
  spec.title = item.title;
  if (!details.author.empty()) spec.author = std::string(tr(STR_AUTHOR)) + ": " + details.author;
  if (!details.repository.empty()) spec.source = std::string(tr(STR_REPOSITORY)) + ": " + details.repository;
  if (!details.detailsUrl.empty()) {
    String response;
    std::string url;
    if (!detailsRequest(url, details.detailsUrl, item)) {
      fail(StrId::STR_FETCH_FEED_FAILED);
      return;
    }
    const int status = pluginhttp::request(session.get(), url, "GET", "", {}, response, MAX_ITEM_DETAILS_RESPONSE);
    const bool html = details.detailsFormat == "html";
    if (status < 200 || status >= 300 || response.length() == 0) {
      LOG_INF("PCAT", "item details fetch failed: HTTP %d", status);
    } else if (html || details.detailsFormat.empty() || details.detailsFormat == "text") {
      spec.description.assign(response.c_str(), response.length());
      spec.descriptionHtml = html;
    } else {
      LOG_INF("PCAT", "unsupported item details format: %s", details.detailsFormat.c_str());
    }
  }
  if (spec.description.empty()) spec.description = std::move(details.description);

  const auto addFact = [&spec](const std::string& fact) {
    if (fact.empty()) return;
    if (!spec.metadata.empty()) spec.metadata += " \xC2\xB7 ";
    spec.metadata += fact;
  };
  if (!item.version.empty()) addFact(std::string(tr(STR_VERSION)) + " " + item.version);
  addFact(item.status);

  const bool updateAvailable = item.status == tr(STR_UPDATE_AVAILABLE);
  spec.actionLabel = updateAvailable ? tr(STR_UPDATE) : (manifest.tracksInstalls() ? tr(STR_INSTALL) : tr(STR_FETCH));

  auto detailsActivity = makeUniqueNoThrow<DetailsActivity>(renderer, mappedInput, std::move(spec));
  if (!detailsActivity) {
    LOG_ERR("PCAT", "OOM: item details");
    return;
  }
  startActivityForResult(std::move(detailsActivity), [this, itemIndex](const ActivityResult& result) {
    if (result.isCancelled || itemIndex < 0 || itemIndex >= static_cast<int>(items.size())) return;
    downloadItem(itemIndex);
  });
}

MappedInputManager::Labels PluginCatalogActivity::footerLabels() {
  if (paintState.popup) {
    return CatalogUiActivity::footerLabels();
  }
  MappedInputManager::Labels labels;
  switch (static_cast<State>(paintState.mode)) {
    case State::BROWSING:
    case State::LIST_PICKER:
    case State::PLUGIN_PICKER: {
      const int count = rowCount();
      const int prevOff = prevRowVisible() ? 1 : 0;
      const int itemSel = paintState.list.selected - prevOff;
      const char* confirmLabel;
      if (static_cast<State>(paintState.mode) != State::BROWSING) {
        confirmLabel = count > 0 ? tr(STR_OPEN) : "";
      } else {
        const bool onItem = itemSel >= 0 && itemSel < static_cast<int>(items.size());
        const bool onDir = manifest.isXmlList() && onItem && items[itemSel].isDir;
        const bool onDetails = !manifest.isXmlList() && onItem && manifest.hasItemDetails();
        confirmLabel = count == 0 ? "" : (onDir ? tr(STR_OPEN) : (onDetails ? tr(STR_DETAILS) : tr(STR_FETCH)));
      }
      // On the top row of a searchable catalog the previous-nav slot becomes
      // Search (front Left), mirroring the OPDS browser's side-button search.
      const bool searchable = static_cast<State>(paintState.mode) == State::BROWSING && manifest.hasSearch() &&
                              paintState.list.selected == 0;
      const char* up = searchable ? tr(STR_SEARCH) : (count > 1 ? tr(STR_DIR_UP) : "");
      const char* down = count > 1 ? tr(STR_DIR_DOWN) : "";
      labels = mappedInput.mapLabels(tr(STR_BACK), confirmLabel, up, down);
      break;
    }
    case State::ERROR:
    case State::NO_TOKEN: {
      const bool canSignIn = static_cast<State>(paintState.mode) == State::NO_TOKEN && manifest.hasDeviceCode();
      labels = mappedInput.mapLabels(tr(STR_BACK), canSignIn ? tr(STR_PLUGIN_SIGN_IN) : tr(STR_RETRY), "", "");
      break;
    }
    case State::DOWNLOADING:
      labels = mappedInput.mapLabels(tr(STR_CANCEL), "", "", "");
      break;
    default:  // CHECK_WIFI / LOADING / AUTH / DONE (and child-activity handoffs)
      labels = mappedInput.mapLabels(tr(STR_BACK), "", "", "");
      break;
  }
  return labels;
}

std::string PluginCatalogActivity::browsingHeaderLabel() const {
  std::string label = catalogTitle;
  if (searchActive) {
    label = std::string(tr(STR_SEARCH)) + ": " + searchQuery;
  } else if (static_cast<State>(paintState.mode) == State::BROWSING && paintState.current_list >= 0 &&
             paintState.current_list < static_cast<int>(manifest.browseLists.size())) {
    label = manifest.browseLists[paintState.current_list].title;
  }
  if (static_cast<State>(paintState.mode) == State::BROWSING && paintState.page > 1) {
    char suffix[16];
    snprintf(suffix, sizeof(suffix), " %d", static_cast<int>(paintState.page));
    label += suffix;
  }
  return label;
}

void PluginCatalogActivity::prepareRows() {
  const bool list = static_cast<State>(paintState.mode) == State::BROWSING ||
                    static_cast<State>(paintState.mode) == State::LIST_PICKER;
  renderedTitle = list ? browsingHeaderLabel() : catalogTitle;
}

const char* PluginCatalogActivity::catalogText(uint32_t handle) const {
  switch (handle) {
    case 0x80000004:
      return static_cast<State>(paintState.mode) == State::PLUGIN_PICKER ? tr(STR_NO_PLUGINS_INSTALLED)
                                                                         : tr(STR_NO_ENTRIES);
    case 0x8000000d:
      return tr(STR_DOWNLOAD_COMPLETE);
    case 0x8000000e:
      return manifest.hasDeviceCode() ? tr(STR_PLUGIN_SIGN_IN_HINT) : tr(STR_PLUGIN_NOT_SIGNED_IN);
    case 0x80000014:
      return authVerifyUrl.c_str();
    case 0x80000015:
      return authUserCode.c_str();
    case 0x80000016:
      return tr(STR_PLUGIN_AUTH_WAITING);
    case 0x80000018:
      return tr(STR_PLUGIN_HUB);
    case 0x80000019:
      return tr(STR_INSTALL);
    case 0x8000001a:
      return tr(STR_HIDE);
    case 0x8000001b:
      return tr(STR_CANCEL);
    default:
      return CatalogActivity::catalogText(handle);
  }
}
void PluginCatalogActivity::paintCatalogResource(const XpUiCommand& command) {
  if (command.resource == 0x80000017) {
    const auto r = command.rect;
    QrUtils::drawQrCode(renderer, Rect{r.x, r.y, r.w, r.h}, authVerifyUrl);
  }
}

bool PluginCatalogActivity::rowAt(int index, XpUiCatalogRow& row) const {
  if (index < 0 || index >= rowCount()) return false;
  row = {};
  if (static_cast<State>(paintState.mode) == State::PLUGIN_PICKER) {
    if (showPluginHubInstallRow && index-- == 0) {
      row.label = tr(STR_PLUGIN_HUB);
      row.subtitle = tr(STR_PLUGIN_HUB_DESCRIPTION);
      row.value = ">";
      return true;
    }
    const auto& plugin = installedPlugins[index];
    row.label = plugin.title.c_str();
    row.subtitle =
        plugin.deviceKind == PluginLocations::DeviceKind::None ? tr(STR_PLUGIN_WEB_ONLY) : plugin.description.c_str();
    if (!plugin.pickerValue.empty()) row.value = plugin.pickerValue.c_str();
  } else if (static_cast<State>(paintState.mode) == State::LIST_PICKER) {
    row.label = manifest.browseLists[index].title.c_str();
  } else {
    if (prevRowVisible() && index-- == 0) {
      row.label = tr(STR_PREV_PAGE);
      row.value = "<";
      return true;
    }
    if (index == static_cast<int>(items.size())) {
      row.label = tr(STR_NEXT_PAGE);
      row.value = ">";
      return true;
    }
    const auto& item = items[index];
    row.label = item.title.c_str();
    row.subtitle = item.author.c_str();
    row.value = item.isDir ? ">" : item.status.c_str();
  }
  if (row.subtitle && !row.subtitle[0]) row.subtitle = nullptr;
  if (row.value && !row.value[0]) row.value = nullptr;
  return true;
}
void PluginCatalogActivity::releaseRows() { closeRouting(); }
