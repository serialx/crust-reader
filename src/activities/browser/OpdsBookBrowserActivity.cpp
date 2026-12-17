#include "OpdsBookBrowserActivity.h"

#include <Arduino.h>
#include <FontCacheManager.h>
#include <FreeInkUIIcon.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <LcpLicense.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <Memory.h>
#include <OpdsFeedParser.h>
#include <OpdsPublicationDoc.h>
#include <OpdsSearchTemplate.h>
#include <ResumableFetch.h>
#include <StreamingJsonParser.h>
#include <Util.h>
#include <WolfsslCrypto.h>
#include <xp_json.h>

#include <iterator>

#include "BookKey.h"
#include "CrossPointSettings.h"
#include "LcpPassphraseStore.h"
#include "MappedInputManager.h"
#include "OpdsTokenStore.h"
#include "activities/util/DetailsActivity.h"
#include "activities/util/KeyboardEntryActivity.h"
#include "components/UITheme.h"
#include "components/icons/opdsIcons.h"
#include "network/HttpDownloader.h"
#include "network/LcpDevice.h"
#include "util/BookCacheUtils.h"
#include "util/OpdsFeedError.h"
#include "util/OpdsFilename.h"
#include "util/UrlUtils.h"

namespace fui = freeink::ui;

namespace {
constexpr unsigned long GO_HOME_MS = 1000;
constexpr char OPDS_STAGING_DIR[] = "/.crosspoint/tmp";
constexpr char OPDS_STAGING_FILE[] = "/.crosspoint/tmp/opds-download.epub";
// ACTION_PAGE values: which pagination link a tab follows.
constexpr int16_t PAGE_FIRST = 0;
constexpr int16_t PAGE_PREV = 1;
constexpr int16_t PAGE_NEXT = 2;
constexpr int16_t PAGE_LAST = 3;

// Accept-Language from the reader's UI language, so servers that localize the
// catalog (e.g. Lirtuel) return it translated. Primary subtag plus an English
// fallback; derived from the exposed LANGUAGE_CODES table (e.g. "FR" -> "fr").
std::string uiAcceptLanguage() {
  const char* code = LANGUAGE_CODES[static_cast<int>(SETTINGS.language)];
  std::string lang;
  for (const char* p = code; *p && *p != '_'; ++p) {
    lang += (*p >= 'A' && *p <= 'Z') ? static_cast<char>(*p + 32) : *p;
  }
  if (lang.empty() || lang == "en") return "en";
  return lang + ",en;q=0.8";
}

// Tells a dead server from a catalog that wants a password; both are a bare
// "failed" to the fetch itself. Read right after a failed fetch.
StrId feedFailureMessage() {
  switch (classifyFeedFailure(HttpDownloader::lastStatus(), HttpDownloader::lastAnswerRedirected())) {
    case OpdsFeedError::Unreachable:
      return StrId::STR_FEED_UNREACHABLE;
    case OpdsFeedError::Unauthorized:
      return StrId::STR_FEED_UNAUTHORIZED;
    case OpdsFeedError::Redirected:
      return StrId::STR_FEED_REDIRECTED;
    case OpdsFeedError::ServerError:
      return StrId::STR_FEED_SERVER_ERROR;
    case OpdsFeedError::Other:
      break;
  }
  return StrId::STR_FETCH_FEED_FAILED;
}
}  // namespace

OpdsBookBrowserActivity::OpdsBookBrowserActivity(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                                 OpdsServer server)
    : CatalogActivity("OpdsBookBrowser", renderer, mappedInput), server(std::move(server)) {}

void OpdsBookBrowserActivity::onEnter() {
  CatalogActivity::onEnter();
  if (!hasUiStorage()) return;
#ifdef CROSSPOINT_UI_ORACLE
  if (uiOracleOpdsEnter(*this)) return;
#endif

  // Configure the OPDS client for this server, restore any persisted token, and
  // reset the per-session auth latches. Accept-Language localizes the catalog
  // (both request header and language-map title resolution).
  const auto normalizedUrl = server.url.empty() ? std::string() : UrlUtils::buildUrl(server.url, {});
  opdsClient.setServer(normalizedUrl, server.username, server.password, server.activeCustomHeaders());
  {
    const OpdsTokens t = OPDS_TOKENS.get(tokenKey());
    opdsClient.setTokens(t.accessToken, t.refreshToken, t.refreshUrl);
  }
  opdsClient.resetAuthState();
  opdsClient.setAcceptLanguage(uiAcceptLanguage());
  opdsClient.onStatus(&OpdsBookBrowserActivity::onClientStatus, this);

  setState(State::CHECK_WIFI);
  statusMessage = tr(STR_CHECKING_WIFI);
  checkAndConnectWifi();
}

void OpdsBookBrowserActivity::onExit() {
  // ActivityManager already holds the render lock during exit.
  closeRouting();
  truncationNotice.clear();
  std::vector<OpdsEntry>().swap(entries);
  navigationHistory.clear();
  if (!detailCoverPath.empty()) {
    if (Storage.exists(detailCoverPath.c_str())) Storage.remove(detailCoverPath.c_str());
    detailCoverPath.clear();
  }
  CatalogActivity::onExit();
}

void OpdsBookBrowserActivity::activateIndex(const int index) {
  const auto& entry = entries[index];
  entry.type == OpdsEntryType::BOOK ? openPublicationDetail(entry) : navigateToEntry(entry);
}

uint8_t OpdsBookBrowserActivity::pageLinks() const {
  return (!pageFirstHref.empty() ? 1 : 0) | (!pagePrevHref.empty() ? 2 : 0) | (!pageNextHref.empty() ? 4 : 0) |
         (!pageLastHref.empty() ? 8 : 0);
}
void OpdsBookBrowserActivity::catalogEffect(const XpUiEffect& effect) {
  if (effect.kind != XP_UI_CATALOG_PAGE) {
    CatalogActivity::catalogEffect(effect);
    return;
  }
  const std::string* href = nullptr;
  switch (effect.value) {
    case PAGE_FIRST:
      href = &pageFirstHref;
      break;
    case PAGE_PREV:
      href = &pagePrevHref;
      break;
    case PAGE_NEXT:
      href = &pageNextHref;
      break;
    case PAGE_LAST:
      href = &pageLastHref;
      break;
    default:
      return;
  }
  if (!href->empty()) followPageLink(*href);
}
const char* OpdsBookBrowserActivity::catalogText(uint32_t handle) const {
  if (handle == 0x8000000c) {
    snprintf(pageText, sizeof(pageText), "%d/%d", pageCurrent, pageTotal);
    return pageText;
  }
  if (handle == XP_UI_CATALOG_TRUNCATION)
    return truncationNotice.text(noticeText, sizeof(noticeText), tr(STR_OPDS_FEED_ENTRY_LIMIT_FORMAT),
                                 tr(STR_OPDS_FEED_ITEMS_TRUNCATED));
  return CatalogActivity::catalogText(handle);
}

// Follow a pagination link. isPaginationHref() keeps the search-term header
// across page turns; navigateToEntry() does the history push and fetch.
void OpdsBookBrowserActivity::followPageLink(const std::string& href) {
  OpdsEntry entry;
  entry.type = OpdsEntryType::NAVIGATION;
  entry.href = href;
  navigateToEntry(entry);
}

void OpdsBookBrowserActivity::setSearchQuery(const std::string& query) {
  ResourceLock resourceLock(*this);
  searchQuery = query;
  headerSearchTitle = query.empty() ? std::string() : "“" + query + "”";
}

// An active search replaces the server name with the quoted query, like the
// library view, so the reader can see what produced the current list. With
// no search, a navigated feed's own title beats the server name.
const char* OpdsBookBrowserActivity::browserTitle() const {
  return !headerSearchTitle.empty() ? headerSearchTitle.c_str()
         : !feedTitle.empty()       ? feedTitle.c_str()
         : server.name.empty()      ? tr(STR_OPDS_BROWSER)
                                    : server.name.c_str();
}

MappedInputManager::Labels OpdsBookBrowserActivity::footerLabels() {
  MappedInputManager::Labels labels;
  switch (getState()) {
    case State::BROWSING: {
      const char* confirmLabel = tr(STR_OPEN);
      if (!entries.empty() && selectedIndex() >= 0 && selectedIndex() < static_cast<int>(entries.size()) &&
          entries[selectedIndex()].type == OpdsEntryType::BOOK) {
        confirmLabel = entries[selectedIndex()].purchase ? tr(STR_OPDS_BUY) : tr(STR_DOWNLOAD);
      }
      const char* searchLabel = (hasSearch() && selectedIndex() == 0) ? tr(STR_SEARCH) : tr(STR_DIR_UP);
      labels = mappedInput.mapLabels(tr(STR_BACK), confirmLabel, searchLabel, tr(STR_DIR_DOWN));
      break;
    }
    case State::DOWNLOADING:
      labels = mappedInput.mapLabels(tr(STR_CANCEL), "", "", "");
      break;
    case State::ERROR:
      labels = mappedInput.mapLabels(tr(STR_BACK), tr(STR_RETRY), "", "");
      break;
    default:
      labels = mappedInput.mapLabels(tr(STR_BACK), "", "", "");
      break;
  }
  return labels;
}

void OpdsBookBrowserActivity::startBrowse() {
  releaseEntries();  // harmless when already empty
  resetSelection();
  beginLoading();
  fetchFeed(currentPath);
}

void OpdsBookBrowserActivity::downloadFinished(bool) {
  // Reload the released catalog (entries were freed for the TLS session).
  startBrowse();
}

void OpdsBookBrowserActivity::fetchFeed(const std::string& path) {
  if (server.url.empty()) {
    fail(StrId::STR_NO_SERVER_URL);
    return;
  }

  const std::string url = UrlUtils::buildUrl(server.url, path);
  OpdsFeedParser parser;
  const auto status = opdsClient.fetchFeed(url, parser);
  // The token state may have changed (renewed, or cleared on failure); persist
  // only when an auth handshake actually ran.
  if (opdsClient.tokensDirty()) persistTokens();
  if (status != freeink::opds::OpdsClient::FetchStatus::Ok) {
    switch (status) {
      case freeink::opds::OpdsClient::FetchStatus::CredentialsMissing:
        fail(StrId::STR_SET_CREDENTIALS_FIRST);
        break;
      case freeink::opds::OpdsClient::FetchStatus::AuthFailed:
        fail(HttpDownloader::lastAnswerRedirected() ? StrId::STR_FEED_REDIRECTED : StrId::STR_OPDS_AUTH_FAILED);
        break;
      case freeink::opds::OpdsClient::FetchStatus::ParseFailed:
        fail(StrId::STR_PARSE_FEED_FAILED);
        break;
      default:
        fail(feedFailureMessage());
        break;
    }
    return;
  }

  ResourceLock resourceLock(*this);
  searchTemplate = parser.getSearchTemplate();
  searchDescriptionUrl = parser.getSearchDescriptionUrl();
  searchTemplateBase = "";  // feed-inline template resolves against the feed URL
  feedTitle = parser.getFeedTitle();

  const auto& nextUrl = parser.getNextPageUrl();
  const auto& prevUrl = parser.getPrevPageUrl();
  pageNextHref = nextUrl;
  pagePrevHref = prevUrl;
  // First/Last rows only when they reach further than Previous/Next.
  pageFirstHref = (!parser.getFirstPageUrl().empty() && !prevUrl.empty() && parser.getFirstPageUrl() != prevUrl)
                      ? parser.getFirstPageUrl()
                      : "";
  pageLastHref = (!parser.getLastPageUrl().empty() && !nextUrl.empty() && parser.getLastPageUrl() != nextUrl)
                     ? parser.getLastPageUrl()
                     : "";
  pageCurrent = parser.currentPage();
  pageTotal = parser.pageCount();
  // Reset the selection before the swap: the render task reads the selected
  // entry under only an empty() guard, and the new feed can be shorter than
  // the old selection.
  resetSelection();
  entries = parser.takeEntries();
  truncationNotice = {parser.truncated(), entries.size(), parser.truncatedEntryTotal()};

  // Pagination occupies the bottom bar, not list rows.
  auto facetRows = parser.takeFacetEntries();
  entries.reserve(entries.size() + facetRows.size());
  // Facet groups (sort orders, filters) come after the catalog content, each
  // under its own section heading.
  entries.insert(entries.end(), std::make_move_iterator(facetRows.begin()), std::make_move_iterator(facetRows.end()));

  // Standard OPDS user collections (loans, reading list, history), advertised
  // as feed-level links, become navigation rows under a "My Account" heading
  // so they are reachable without pasting a URL. Authentication kicks in when
  // one is opened. Only surfaced on the catalog root (no navigation history),
  // since the same links repeat on every feed.
  if (navigationHistory.empty()) {
    struct UserLink {
      const std::string& href;
      const char* label;  // tr()'d value; runtime StrId can't go through the macro
    };
    const UserLink userLinks[] = {
        {parser.getShelfUrl(), tr(STR_OPDS_SHELF)},
        {parser.getWishlistUrl(), tr(STR_OPDS_WISHLIST)},
        {parser.getHistoryUrl(), tr(STR_OPDS_HISTORY)},
    };
    bool firstUserLink = true;
    for (const auto& link : userLinks) {
      if (link.href.empty() || entries.size() >= OpdsLimits::MAX_ENTRIES) continue;
      OpdsEntry entry;
      entry.type = OpdsEntryType::NAVIGATION;
      entry.title = link.label;
      entry.href = link.href;
      if (firstUserLink) {
        entry.heading = tr(STR_OPDS_MY_ACCOUNT);
        firstUserLink = false;
      }
      entries.push_back(std::move(entry));
    }
  }
  if (truncationNotice.truncated) {
    LOG_INF("OPDS", "Feed truncated to fit memory");
  }

  setState(entries.empty() ? State::ERROR : State::BROWSING);
  if (entries.empty()) errorMessage = tr(STR_NO_ENTRIES);
  requestUpdate();
}

bool OpdsBookBrowserActivity::rowAt(int index, XpUiCatalogRow& row) const {
  if (index < 0 || index >= static_cast<int>(entries.size())) return false;
  const auto& entry = entries[index];
  row.label = entry.id == OPDS_SEE_ALL_ID ? tr(STR_OPDS_SEE_ALL) : entry.title.c_str();
  if (!entry.heading.empty()) row.heading = entry.heading.c_str();
  if (entry.type == OpdsEntryType::BOOK && !entry.author.empty()) row.subtitle = entry.author.c_str();
  if (entry.type == OpdsEntryType::NAVIGATION) row.value = entry.detail.empty() ? ">" : entry.detail.c_str();
  if (entry.type == OpdsEntryType::BOOK && entry.purchase && !entry.detail.empty()) row.value = entry.detail.c_str();
  return true;
}

void OpdsBookBrowserActivity::releaseEntries() {
  ResourceLock resourceLock(*this);
  // The app's interaction table holds row indices (and hit rects) for the old
  // entries; stop routing touches against it until the next render.
  closeRouting();
  truncationNotice.clear();
  std::vector<OpdsEntry>().swap(entries);
}

void OpdsBookBrowserActivity::navigateToEntry(const OpdsEntry& entry) {
  navigationHistory.push_back(currentPath);
  searchQueryHistory.push_back(searchQuery);
  // Following a results page (first/previous/next/last) stays within the
  // same search; any other navigation leaves it.
  if (!isPaginationHref(entry.href)) setSearchQuery("");
  // Resolve to a full URL so sub-sub-navigation retains parent path context
  const std::string feedUrl = UrlUtils::buildUrl(server.url, currentPath);
  currentPath = UrlUtils::buildUrl(feedUrl, entry.href);

  startBrowse();
}

void OpdsBookBrowserActivity::navigateBack() {
  if (navigationHistory.empty() || mappedInput.getHeldTime() >= GO_HOME_MS) {
    onGoHome();
    return;
  }
  currentPath = navigationHistory.back();
  navigationHistory.pop_back();
  if (!searchQueryHistory.empty()) {
    setSearchQuery(searchQueryHistory.back());
    searchQueryHistory.pop_back();
  }
  startBrowse();
}

void OpdsBookBrowserActivity::onBackButton() { navigateBack(); }

// SD destination from the configured download folder + filename format.
std::string OpdsBookBrowserActivity::downloadDestination(const OpdsEntry& book) {
  // opdsDownloadFolder is already a null-terminated char[64]; use it directly —
  // no std::string copy. exists()/mkdir() take const char*.
  const char* folder = SETTINGS.opdsDownloadFolder;  // "" => SD root
  bool haveFolder = folder[0] != '\0';
  if (haveFolder && !Storage.exists(folder) && !Storage.mkdir(folder)) {
    // exists()-guard first: mkdir's return-on-existing is unconfirmed, and every
    // existing caller checks exists() before mkdir. On real failure, fall back
    // to SD root so the download is never lost.
    LOG_ERR("OPDS", "mkdir failed for %s, using SD root", folder);
    haveFolder = false;
  }
  // Titles are unbounded (a fixed char[] would truncate). Cold path (a
  // multi-second download follows), so one reserve'd owning string is right.
  std::string filename;
  filename.reserve(96);
  if (haveFolder) filename += folder;
  filename += '/';
  filename += opdsBookFilename(book.author, book.title, static_cast<OpdsFilenameFormat>(SETTINGS.opdsFilenameFormat));
  return filename;
}

// A purchase link (or any misbehaving endpoint) can answer 200 with an HTML
// page; a real EPUB is a ZIP container. Check the magic before accepting the
// file, then register it with the caches. False = rejected (fail() called).
bool OpdsBookBrowserActivity::verifyAndRegisterEpub(const std::string& filename) {
  uint8_t magic[4] = {0};
  {
    HalFile check;
    if (Storage.openFileForRead("OPDS", filename.c_str(), check)) {
      check.read(magic, sizeof(magic));
    }
    if (check.isOpen()) check.close();  // close before any remove() on the same path
  }
  if (!(magic[0] == 'P' && magic[1] == 'K' && magic[2] == 3 && magic[3] == 4)) {
    LOG_ERR("OPDS", "Downloaded file is not an EPUB (magic %02x%02x%02x%02x)", magic[0], magic[1], magic[2], magic[3]);
    Storage.remove(filename.c_str());
    fail(StrId::STR_OPDS_NOT_A_BOOK);
    return false;
  }
  clearBookCache(filename);
  library::markLibraryIndexDirty();
  return true;
}

void OpdsBookBrowserActivity::downloadBook(const OpdsEntry& book) {
  if (book.lcpLicense) {
    downloadLcpBook(book);
    return;
  }
  beginDownload(book.title);

  // Build full download URL relative to the current feed, not the root server URL
  const std::string feedUrl = UrlUtils::buildUrl(server.url, currentPath);
  std::string downloadUrl = UrlUtils::buildUrl(feedUrl, book.href);

  // Indirect acquisition (OPDS 2.0 5.3): the link points at a publication
  // document, not the EPUB. The client fetches it and resolves the real
  // download link. Library loans behind this are usually LCP-encrypted, which
  // the reader can't open; the post-download EPUB check reports that cleanly.
  if (book.indirect) {
    std::string resolved;
    bool resolvedEpub = false;
    if (!opdsClient.resolveIndirect(downloadUrl, resolved, resolvedEpub)) {
      fail(StrId::STR_OPDS_NOT_A_BOOK);
      return;
    }
    downloadUrl = resolved;
  }
  std::string filename = downloadDestination(book);
  // The server's file name is known only once the response arrives, so stage
  // the book in a hidden folder and move it into place afterwards.
  const bool serverFilename =
      static_cast<OpdsFilenameFormat>(SETTINGS.opdsFilenameFormat) == OpdsFilenameFormat::ServerFilename &&
      Storage.ensureDirectoryExists(OPDS_STAGING_DIR);
  const std::string downloadPath = serverFilename ? std::string(OPDS_STAGING_FILE) : filename;
  LOG_DBG("OPDS", "Downloading: %s -> %s", downloadUrl.c_str(), downloadPath.c_str());

  // The selected book data is now copied into the download URL, filename, and
  // status line. Reclaim the catalog while TLS owns its record buffers; reload
  // the current feed when the transfer finishes.
  releaseEntries();

  std::string disposition;
  HttpDownloader::DownloadError result;
  for (int attempt = 0; attempt < 2; ++attempt) {
    {
      const freeink::opds::HttpAuth dlAuth = opdsClient.downloadAuth(downloadUrl);
      std::vector<HttpDownloader::Header> headers = dlAuth.headers;
      if (!dlAuth.bearer.empty()) headers.push_back({"Authorization", "Bearer " + dlAuth.bearer});
      result = downloadFile(downloadUrl, downloadPath, dlAuth.username, dlAuth.password, headers, nullptr, nullptr,
                            serverFilename ? &disposition : nullptr);
    }
    if (attempt != 0 || result != HttpDownloader::UNAUTHORIZED || HttpDownloader::lastStatus() != 401 ||
        HttpDownloader::lastAnswerRedirected() ||
        freeink::fetchOrigin(downloadUrl) !=
            freeink::fetchOrigin(server.url.empty() ? std::string() : UrlUtils::buildUrl(server.url, {})) ||
        cancelDownload)
      break;
    std::string title;
    {
      ResourceLock lock(*this);
      title = std::move(statusMessage);
    }
    const bool authenticated = opdsClient.authenticateDownload(downloadUrl);
    {
      ResourceLock lock(*this);
      statusMessage = std::move(title);
    }
    if (opdsClient.tokensDirty()) persistTokens();
    if (cancelDownload) {
      result = HttpDownloader::ABORTED;
      break;
    }
    if (!authenticated) break;
  }

  if (result == HttpDownloader::OK && serverFilename) {
    const std::string name = opdsServerFilename(disposition, downloadUrl);
    if (!name.empty()) filename.replace(filename.rfind('/') + 1, std::string::npos, name);
    if (!Storage.replaceFile(downloadPath.c_str(), filename.c_str())) {
      LOG_ERR("OPDS", "Failed to move download to %s", filename.c_str());
      Storage.remove(downloadPath.c_str());
      result = HttpDownloader::FILE_ERROR;
    }
  }
  if (result == HttpDownloader::OK && !verifyAndRegisterEpub(filename)) return;
  finishDownload(result);
}

// LCP acquisition: the href is a small license document (.lcpl), not the
// book. Fetch it with the catalog's credentials, have the fulfillment
// service embed it into the encrypted EPUB, then ask for the passphrase and
// store the unwrapped content key as the book's device-wrapped .key sidecar.
// From there the standard protected-read path opens it; the reader itself
// carries no LCP knowledge.
void OpdsBookBrowserActivity::downloadLcpBook(const OpdsEntry& book) {
  beginDownload(book.title);

  const std::string feedUrl = UrlUtils::buildUrl(server.url, currentPath);
  const std::string licenseUrl = UrlUtils::buildUrl(feedUrl, book.href);

  // The license fetch uses the catalog's own credentials; the fulfillment
  // service only ever sees the license document itself.
  std::string licenseText;
  {
    int status = 0;
    HttpDownloader::FetchOptions options;
    const freeink::opds::HttpAuth auth = opdsClient.downloadAuth(licenseUrl);
    options.username = auth.username;
    options.password = auth.password;
    options.bearer = auth.bearer;
    options.headers = auth.headers;
    options.statusOut = &status;
    constexpr size_t MAX_LICENSE_BYTES = 256 * 1024;
    const bool ok = HttpDownloader::fetchUrl(
        licenseUrl,
        [&licenseText](const uint8_t* data, size_t len) {
          if (licenseText.size() + len > MAX_LICENSE_BYTES) return false;
          licenseText.append(reinterpret_cast<const char*>(data), len);
          return true;
        },
        options);
    if (!ok || licenseText.empty()) {
      LOG_ERR("OPDS", "LCP license fetch failed (status %d)", status);
      fail(StrId::STR_FETCH_FEED_FAILED);
      return;
    }
  }

  freeink::content::LcpLicense license;
  if (!freeink::content::parseLcpLicense(licenseText.data(), licenseText.size(), &license)) {
    fail(StrId::STR_OPDS_NOT_A_BOOK);
    return;
  }
  // No profile gate here: key derivation is entirely server-side (the
  // /unlock endpoint answers 422 for profiles it cannot serve), so this
  // firmware works unchanged when the service gains the production profile.

  const std::string filename = downloadDestination(book);
  LOG_DBG("OPDS", "LCP fulfill: %s -> %s", licenseUrl.c_str(), filename.c_str());

  // Reclaim the catalog while TLS owns its record buffers, as for a plain
  // download; downloadFile() gates the heap and pumps cancel input.
  releaseEntries();
  const auto result = downloadFile(freeink::content::LCP_FULFILL_URL, filename, "", "", {}, &licenseText,
                                   "application/vnd.readium.lcp.license.v1.0+json");
  if (result != HttpDownloader::OK) {
    finishDownload(result);
    return;
  }
  if (!verifyAndRegisterEpub(filename)) return;

  pendingLcpLicense = std::move(license);
  pendingLcpLicenseText = std::move(licenseText);
  pendingLcpPath = filename;
  startLcpUnlock();
}

// One /unlock round trip with an already-derived user-key hash. Terminal
// failures (unsupported profile, network, key store) call fail() themselves.
OpdsBookBrowserActivity::LcpUnlock OpdsBookBrowserActivity::requestLcpUnlock(const std::string& userKeyHex) {
  {
    ResourceLock resourceLock(*this);
    statusMessage = tr(STR_LOADING);
  }
  requestUpdate(true);

  std::string deviceId;
  bool notEnrollable = false;
  if (!lcpdevice::ensureEnrolled(deviceId, notEnrollable)) {
    fail(notEnrollable ? StrId::STR_LCP_OFFICIAL_BUILD : StrId::STR_DOWNLOAD_FAILED);
    return LcpUnlock::Failed;
  }

  // Fulfillment forwards the original license. Here it becomes a field in a new JSON request.
  if (!xp_json_license_document(reinterpret_cast<const uint8_t*>(pendingLcpLicenseText.data()),
                                pendingLcpLicenseText.size(), StreamingJsonParser::MAX_NESTING)) {
    fail(StrId::STR_DOWNLOAD_FAILED);
    return LcpUnlock::Failed;
  }

  // Up to two attempts: a 401 means the registry no longer knows this device
  // (revoked or reset), so re-enroll fresh once and retry.
  for (int attempt = 0; attempt < 2; ++attempt) {
    std::string request;
    request.reserve(pendingLcpLicenseText.size() + 160);
    const auto quoted = [&request](const std::string& value) {
      xp_json_write_string(reinterpret_cast<const uint8_t*>(value.data()), value.size(), &request,
                           [](void* out, const uint8_t* bytes, size_t len) {
                             static_cast<std::string*>(out)->append(reinterpret_cast<const char*>(bytes), len);
                           });
    };
    request += "{\"device_id\":";
    quoted(deviceId);
    request += ",\"user_key\":";
    quoted(userKeyHex);
    request += ",\"license\":";
    request += pendingLcpLicenseText;  // verbatim: it parsed as JSON at download time
    request += '}';

    std::string response;
    int status = 0;
    const bool ok = HttpDownloader::postForm(freeink::content::LCP_UNLOCK_URL, request, response, &status);
    if (status == 401 && attempt == 0) {
      lcpdevice::forget();
      if (!lcpdevice::ensureEnrolled(deviceId, notEnrollable)) break;
      continue;
    }
    if (status == 403) return LcpUnlock::WrongPassphrase;
    if (status == 422) {
      fail(StrId::STR_LCP_UNSUPPORTED);
      return LcpUnlock::Failed;
    }
    LcpWrappedKey wrapped;
    int64_t expiresAt = 0;
    uint8_t contentKey[32];
    if (!ok || !parseUnlockResponse(response, &wrapped, &expiresAt) ||
        !lcpdevice::unwrapContentKey(wrapped.epk, wrapped.iv, wrapped.ct, wrapped.tag, contentKey)) {
      LOG_ERR("OPDS", "LCP unlock failed (status %d)", status);
      break;
    }
    if (!bookkey::write(pendingLcpPath, contentKey, sizeof(contentKey), expiresAt)) break;
    return LcpUnlock::Ok;
  }
  fail(StrId::STR_DOWNLOAD_FAILED);
  return LcpUnlock::Failed;
}

// Entry point after fulfillment: a hash saved for this provider skips the
// prompt entirely; only a stale one (403) falls through to the keyboard.
void OpdsBookBrowserActivity::startLcpUnlock() {
  if (!pendingLcpLicense.provider.empty()) {
    const std::string saved = LCP_PASSPHRASES.get(pendingLcpLicense.provider);
    if (!saved.empty()) {
      switch (requestLcpUnlock(saved)) {
        case LcpUnlock::Ok:
          downloadFinished(false);
          return;
        case LcpUnlock::Failed:
          return;
        case LcpUnlock::WrongPassphrase:
          break;  // the library changed the passphrase: ask the reader
      }
    }
  }
  promptLcpPassphrase(/*retry=*/false);
}

void OpdsBookBrowserActivity::promptLcpPassphrase(const bool retry) {
  {
    ResourceLock resourceLock(*this);
    setState(State::AUTH);
    statusMessage = tr(STR_LCP_PASSPHRASE);
  }
  requestUpdate();
  // The license's hint is the prompt the provider wrote for this passphrase.
  const char* title = retry                             ? tr(STR_LCP_WRONG_PASSPHRASE)
                      : !pendingLcpLicense.hint.empty() ? pendingLcpLicense.hint.c_str()
                                                        : tr(STR_LCP_PASSPHRASE);
  auto keyboard = makeUniqueNoThrow<KeyboardEntryActivity>(renderer, mappedInput, title);
  if (!keyboard) {
    fail(StrId::STR_MEMORY_ERROR);
    return;
  }
  startActivityForResult(std::move(keyboard), [this](const ActivityResult& result) {
    if (result.isCancelled) {
      // Keep the book: without its key the reader shows the DRM message, and
      // re-downloading the title re-offers the passphrase prompt.
      downloadFinished(false);
      return;
    }
    const std::string pass = std::get<KeyboardResult>(result.data).text;
    // The device only hashes the passphrase; profile key derivation (and the
    // production profile's confidential transform, once certified) lives in
    // the LCP service. The hash travels over TLS to our own endpoint — the
    // same material LCP license servers receive at provisioning time.
    freeink::content::WolfsslCrypto crypto;
    uint8_t userKey[32];
    freeink::content::lcpUserKey(crypto, pass.data(), pass.size(), userKey);
    char userKeyHex[65];
    for (int i = 0; i < 32; i++) snprintf(userKeyHex + i * 2, 3, "%02x", userKey[i]);

    switch (requestLcpUnlock(userKeyHex)) {
      case LcpUnlock::Ok:
        // Remember the working hash per provider so the next borrow from
        // this library skips the prompt. Best-effort: on failure the reader
        // just types it again next time.
        if (!pendingLcpLicense.provider.empty()) LCP_PASSPHRASES.put(pendingLcpLicense.provider, userKeyHex);
        downloadFinished(false);
        return;
      case LcpUnlock::WrongPassphrase:
        promptLcpPassphrase(/*retry=*/true);
        return;
      case LcpUnlock::Failed:
        return;
    }
  });
}

// {content_key: {epk, iv, ct, tag}, expires: <epoch seconds>} from /unlock;
// the key stays wrapped here and is opened by lcpdevice::unwrapContentKey.
bool OpdsBookBrowserActivity::parseUnlockResponse(const std::string& response, LcpWrappedKey* wrapped,
                                                  int64_t* expiresAt) {
  struct Ctx {
    char pending[16] = {0};
    LcpWrappedKey* out = nullptr;
    int64_t expires = 0;
  } ctx;
  ctx.out = wrapped;
  JsonCallbacks callbacks = {};
  callbacks.ctx = &ctx;
  callbacks.onKey = [](void* ud, const char* key, size_t len) {
    auto& c = *static_cast<Ctx*>(ud);
    const size_t n = len < sizeof(c.pending) - 1 ? len : sizeof(c.pending) - 1;
    memcpy(c.pending, key, n);
    c.pending[n] = '\0';
  };
  callbacks.onString = [](void* ud, const char* value, size_t len) {
    const auto& c = *static_cast<const Ctx*>(ud);
    const size_t n = len < 128 ? len : 128;
    if (strcmp(c.pending, "epk") == 0) c.out->epk.assign(value, n);
    if (strcmp(c.pending, "iv") == 0) c.out->iv.assign(value, n);
    if (strcmp(c.pending, "ct") == 0) c.out->ct.assign(value, n);
    if (strcmp(c.pending, "tag") == 0) c.out->tag.assign(value, n);
  };
  callbacks.onNumber = [](void* ud, const char* value, size_t) {
    auto& c = *static_cast<Ctx*>(ud);
    if (strcmp(c.pending, "expires") == 0) c.expires = strtoll(value, nullptr, 10);
  };
  callbacks.onBool = [](void*, bool) {};
  callbacks.onNull = [](void*) {};
  callbacks.onObjectStart = [](void*) {};
  callbacks.onObjectEnd = [](void*) {};
  callbacks.onArrayStart = [](void*) {};
  callbacks.onArrayEnd = [](void*) {};
  StreamingJsonParser parser(callbacks);
  parser.feed(response.data(), response.size());
  if (parser.hasError() || wrapped->epk.empty() || wrapped->iv.empty() || wrapped->ct.empty() || wrapped->tag.empty()) {
    return false;
  }
  *expiresAt = ctx.expires > 0 ? ctx.expires : 0;
  return true;
}

// Open the publication detail page: fetch the publication's self-document for
// full metadata + availability, then show it with an acquire button. The
// catalog list and SD font caches are released first (rebuilt on Back) to keep
// the most heap free for the TLS fetch, exactly like a download.
void OpdsBookBrowserActivity::openPublicationDetail(const OpdsEntry& entry) {
  detailBook = entry;
  OpdsPublication publication;

  const std::string feedUrl = UrlUtils::buildUrl(server.url, currentPath);
  const bool haveSelf = !entry.selfHref.empty();
  const std::string docUrl = UrlUtils::buildUrl(feedUrl, haveSelf ? entry.selfHref : entry.href);

  beginLoading();

  {
    RenderLock lock;  // A loading repaint can still be using the SD font caches.
    releaseEntries();
    if (auto* fcm = renderer.getFontCacheManager()) fcm->releaseSdFontCaches();
  }

  if (haveSelf) {
    opdsClient.fetchPublication(docUrl, publication);
  }

  if (!publication.valid) {
    // No self link, or the fetch/parse failed: show what the list row had.
    publication = {};
    publication.title = detailBook.title;
    publication.author = detailBook.author;
    if (!detailBook.href.empty()) publication.acquisitionHref = UrlUtils::buildUrl(feedUrl, detailBook.href);
    publication.indirect = detailBook.indirect;
    publication.purchase = detailBook.purchase;
    if (detailBook.purchase) publication.price = detailBook.detail;
    publication.valid = !detailBook.title.empty();
  }
  // Feed-inline fallbacks: without a publication self document (OPDS 1.x, or
  // OPDS 2.0 servers like Mayberry that inline everything) the feed entry is
  // the only source for the description and cover. Also fills gaps when a
  // document exists but omits one of them.
  if (publication.description.empty()) publication.description = detailBook.description;
  if (publication.coverHref.empty() && !detailBook.coverHref.empty()) {
    publication.coverHref = UrlUtils::buildUrl(feedUrl, detailBook.coverHref);
  }

  // Resolve the acquisition to an absolute URL against the document it came
  // from; downloadBook() resolves against the feed, so an absolute URL is used
  // verbatim.
  if (!publication.acquisitionHref.empty()) {
    detailBook.href = UrlUtils::buildUrl(docUrl, publication.acquisitionHref);
    detailBook.indirect = publication.indirect;
    detailBook.purchase = publication.purchase;
  }

  // Fetch the cover art (best-effort) while entries and font caches are still
  // released, so the TLS transfer has maximum heap. Resolved against the
  // document the cover href came from.
  loadDetailCover(haveSelf ? docUrl : feedUrl, publication.coverHref);

  DetailsSpec spec;
  spec.header = browserTitle();
  spec.title = std::move(publication.title);
  spec.author = std::move(publication.author);
  spec.showCover = true;
  spec.coverPath = detailCoverPath;
  fillDetailInfo(publication, spec);
  spec.descriptionHeading = tr(STR_OPDS_ABOUT_BOOK);
  spec.description = std::move(publication.description);
  spec.descriptionHtml = true;  // publication documents may carry markup; plain text parses as-is
  spec.actionLabel = acquireLabel(publication.availability);

  auto details = makeUniqueNoThrow<DetailsActivity>(renderer, mappedInput, std::move(spec));
  if (!details) {
    LOG_ERR("OPDS", "OOM: publication details");
    startBrowse();
    return;
  }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!detailCoverPath.empty()) details->useTemporaryCover(detailCoverPath);
#endif
  startActivityForResult(std::move(details), [this](const ActivityResult& result) {
    if (!detailCoverPath.empty()) {
      if (Storage.exists(detailCoverPath.c_str())) Storage.remove(detailCoverPath.c_str());
      detailCoverPath.clear();
    }
    if (result.isCancelled) {
      startBrowse();  // entries were released for heap; rebuild the catalog we came from
    } else {
      downloadBook(detailBook);
    }
  });
}

// Downloads the publication's cover art to an SD temp file for the detail page.
// A cover is optional chrome: any failure just leaves the placeholder, never
// blocks the page.
void OpdsBookBrowserActivity::loadDetailCover(const std::string& docUrl, const std::string& coverHref) {
  if (!detailCoverPath.empty()) {
    if (Storage.exists(detailCoverPath.c_str())) Storage.remove(detailCoverPath.c_str());
    detailCoverPath.clear();
  }
  if (coverHref.empty()) return;

  const std::string url = UrlUtils::buildUrl(docUrl, coverHref);
  // The decoder factory picks JPEG vs PNG by file extension; name the temp to
  // match. Default to JPEG (the common case, and content-negotiated URLs with
  // no extension).
  std::string lower;
  lower.reserve(url.size());
  for (const char c : url) lower += static_cast<char>((c >= 'A' && c <= 'Z') ? c + 32 : c);
  const bool isPng = lower.find(".png") != std::string::npos;
  std::string tmp = "/.crosspoint/opds_cover";
  tmp += isPng ? ".png" : ".jpg";

  if (ESP.getFreeHeap() < HttpDownloader::MIN_TLS_FREE_HEAP) {
    LOG_INF("OPDS", "Skipping cover: low heap");
    return;
  }
  const freeink::opds::HttpAuth auth = opdsClient.downloadAuth(url);
  std::vector<HttpDownloader::Header> headers = auth.headers;
  if (!auth.bearer.empty()) headers.push_back({"Authorization", "Bearer " + auth.bearer});
  const auto result = HttpDownloader::downloadToFile(url, tmp, nullptr, nullptr, auth.username, auth.password, headers);
  if (result != HttpDownloader::OK) {
    LOG_ERR("OPDS", "Cover download failed: %d", static_cast<int>(result));
    if (Storage.exists(tmp.c_str())) Storage.remove(tmp.c_str());
    return;
  }
  detailCoverPath = std::move(tmp);
}

// Formats the availability and metadata lines of the details page.
void OpdsBookBrowserActivity::fillDetailInfo(const OpdsPublication& publication, DetailsSpec& spec) {
  const OpdsAvailability& av = publication.availability;
  if (av.present()) {
    const char* stateStr = av.state == "available"     ? tr(STR_OPDS_AVAILABLE)
                           : av.state == "ready"       ? tr(STR_OPDS_READY)
                           : av.state == "reserved"    ? tr(STR_OPDS_RESERVED)
                           : av.state == "unavailable" ? tr(STR_OPDS_UNAVAILABLE)
                                                       : nullptr;
    if (stateStr) spec.status = stateStr;
    if (av.copiesTotal >= 0) {
      char b[64];
      snprintf(b, sizeof(b), tr(STR_OPDS_COPIES), av.copiesAvailable < 0 ? 0 : av.copiesAvailable, av.copiesTotal);
      spec.copies = b;
    }
    // The reader's own queue position is more useful than the raw holds count.
    if (av.holdsPosition >= 0) {
      char b[48];
      snprintf(b, sizeof(b), tr(STR_OPDS_HOLD_POSITION), av.holdsPosition);
      spec.holds = b;
    } else if (av.holdsTotal >= 0) {
      char b[48];
      snprintf(b, sizeof(b), tr(STR_OPDS_HOLDS), av.holdsTotal);
      spec.holds = b;
    }
  }

  if (!publication.purchase && !publication.price.empty()) {
    spec.metadata = publication.price;
  } else if (!publication.publisher.empty()) {
    spec.metadata = publication.publisher;
  }
}

const char* OpdsBookBrowserActivity::acquireLabel(const OpdsAvailability& av) const {
  if (detailBook.purchase) return tr(STR_OPDS_BUY);
  if (!detailBook.indirect) return tr(STR_DOWNLOAD);
  // Borrowable (library loan): offer to place a hold when no copy is free.
  const bool noCopies = av.state == "unavailable" || (av.copiesAvailable == 0 && av.copiesTotal > 0);
  return noCopies ? tr(STR_OPDS_PLACE_HOLD) : tr(STR_OPDS_BORROW);
}

// Login can take several seconds (TLS handshakes across the catalog and its
// SSO); reflect the client's phase in the status line so the screen isn't
// frozen on the previous message.
void OpdsBookBrowserActivity::onClientStatus(void* ctx, const freeink::opds::ClientPhase phase) {
  auto* self = static_cast<OpdsBookBrowserActivity*>(ctx);
  ResourceLock resourceLock(*self);
  self->statusMessage = phase == freeink::opds::ClientPhase::SigningIn ? tr(STR_OPDS_SIGNING_IN) : tr(STR_LOADING);
  self->requestUpdate(true);
}

bool OpdsBookBrowserActivity::persistTokens() {
  OpdsTokens tokens;
  tokens.accessToken = opdsClient.accessToken();
  tokens.refreshToken = opdsClient.refreshToken();
  tokens.refreshUrl = opdsClient.refreshUrl();
  const bool persisted = OPDS_TOKENS.put(tokenKey(), tokens);
  if (!persisted) {
    // Best-effort cache: on failure the reader just re-authenticates next
    // session. Report it so the caller can detect it, rather than swallowing it.
    LOG_ERR("OPDS", "Failed to persist OPDS tokens for %s", server.url.c_str());
  }
  return persisted;
}

// Resolves the search template lazily: OPDS 1.x servers such as calibre-web,
// COPS and Kavita publish it in a separate OpenSearch description document
// instead of inlining it in the feed.
bool OpdsBookBrowserActivity::ensureSearchTemplate() {
  if (!searchTemplate.empty()) return true;
  if (searchDescriptionUrl.empty()) return false;

  const std::string feedUrl = UrlUtils::buildUrl(server.url, currentPath);
  const std::string descUrl = UrlUtils::buildUrl(feedUrl, searchDescriptionUrl);
  std::string tmpl;
  if (!opdsClient.fetchSearchTemplate(descUrl, tmpl)) return false;
  searchTemplate = std::move(tmpl);
  searchTemplateBase = descUrl;  // relative templates resolve against the description doc
  return true;
}

void OpdsBookBrowserActivity::performSearch(const std::string& query) {
  if (query.empty()) {
    setState(State::BROWSING);
    requestUpdate();
    return;
  }

  beginLoading();

  if (!ensureSearchTemplate()) {
    fail(StrId::STR_FETCH_FEED_FAILED);
    return;
  }

  // Expand the template first: buildUrl percent-encodes braces, so a raw
  // template must never pass through URL resolution.
  const std::string expanded = expandOpdsSearchTemplate(searchTemplate, opdsPercentEncode(query));
  const std::string base =
      searchTemplateBase.empty() ? UrlUtils::buildUrl(server.url, currentPath) : searchTemplateBase;
  const std::string url = UrlUtils::buildUrl(base, expanded);

  navigationHistory.push_back(currentPath);
  searchQueryHistory.push_back(searchQuery);
  setSearchQuery(query);
  currentPath = url;

  startBrowse();
}
