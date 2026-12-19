#pragma once
#include <I18n.h>

#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "PluginCatalogPaging.h"
#include "activities/CatalogActivity.h"
#include "network/HttpDownloader.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"

class HalFile;
namespace freeink {
class SecureHttpClient;
}

// Picker entry; an empty manifestPath marks an inert browser-only plugin.
struct PluginRef {
  std::string name;          // folder name
  std::string dir;           // exact discovered installation directory
  std::string title;         // from device.json or manifest.json (falls back to name)
  std::string description;   // one-line summary, if provided
  std::string pickerValue;   // installed version (if valid) and optional chevron
  std::string manifestPath;  // device.json path, "" for a web-only plugin
  std::string readmePath;    // README.md path when present
  PluginLocations::DeviceKind deviceKind = PluginLocations::DeviceKind::None;
};

// Build the picker list from an existing plugin scan; metadata is owned by the
// picker. Taking the scan lets the caller share it with the event-subscription
// refresh, so the SD plugin roots are walked once per screen entry.
std::vector<PluginRef> discoverPlugins(const std::vector<PluginLocations::Entry>& discovered);

// Manifest-driven picker, catalog, download, and sign-in screens.
// See docs/sd-plugins.md for the device.json schema.
class PluginCatalogActivity final : public CatalogActivity {
 public:
#ifdef CROSSPOINT_UI_ORACLE
  friend bool uiOraclePluginEnter(PluginCatalogActivity&);
#endif
  // Out-of-line construction/destruction needs the complete SecureHttpClient type.
  explicit PluginCatalogActivity(GfxRenderer& renderer, MappedInputManager& mappedInput, bool rootMode = false);
  ~PluginCatalogActivity() override;

  void onEnter() override;
  void render(RenderLock&&) override;
  void onExit() override;

 private:
  struct Manifest {
    // Shared on-SD token and flat {cfg.KEY} configuration.
    std::string tokenFile, tokenPath;
    std::string configFile;
    // JSON uses dotted field paths; XML uses element/attribute selectors.
    std::string browseFormat;
    // Browse request: templates may use {token}, {cfg.KEY}, {page}, {offset}, {limit}.
    pluginhttp::RequestSpec browseReq;
    std::string itemsPath;  // JSON: dotted path to the item array; "" = response root
    // JSON field paths (dotted); XML field selectors ("elem", "elem@attr", "@attr").
    std::string titlePath, authorPath, idPath, urlPath;
    // Optional JSON detail fields are streamed only for the selected item so a
    // page of long descriptions/repository metadata does not stay in DRAM.
    std::string descriptionPath, detailAuthorPath, repositoryPath;
    std::string detailsUrlPath, detailsFormatPath;
    // Compare this item field against the installed manifest version for badges.
    std::string versionPath;
    // Optional catalog-entry compatibility fields. Empty paths mean no
    // restriction; entries that omit the mapped values remain visible.
    std::string compatFamilyPath, compatApiMinPath, compatRequiresPath;
    bool tracksInstalls() const { return !versionPath.empty(); }
    bool hasItemDetails() const {
      return tracksInstalls() || !descriptionPath.empty() || !repositoryPath.empty() || !detailsUrlPath.empty();
    }
    bool filtersCompatibility() const {
      return !compatFamilyPath.empty() || !compatApiMinPath.empty() || !compatRequiresPath.empty();
    }
    int pageSize = 8;
    // Named JSON views override the browse URL/body; Back returns to their picker.
    struct BrowseList {
      std::string title, url, body, id;
      std::string noticeId, noticeTitle, noticeMessage, noticeConfirm, noticeCancel;
      bool hasNotice() const { return !noticeMessage.empty(); }
    };
    std::vector<BrowseList> browseLists;
    // Optional remote index that supplies the named JSON views dynamically.
    std::string browseListsUrl, listOrigin;
    pluginhttp::Headers listsHeaders;
    std::string listsItemsPath, listsTitlePath, listsUrlPath, listsIdPath, listsRequiresPath;
    size_t fixedListCount = 0;
    // JSON search overrides URL/body independently; empty fields reuse browse.
    std::string searchUrl, searchBody;
    bool hasSearch() const { return (!searchUrl.empty() || !searchBody.empty()) && browseFormat != "xml"; }
    // XML list options:
    std::string xmlItem;                     // local-name of the repeating element (required)
    std::string xmlContainer;                // local-name whose presence marks a navigable folder
    bool xmlSkipSelf = false;                // drop the entry whose url equals the request url
    bool xmlResolveUrls = false;             // resolve url field against the request origin
    std::vector<std::string> xmlExtensions;  // allowed file extensions ("" = all)

    bool isXmlList() const { return browseFormat == "xml"; }
    // Empty dlUrlPath means a direct URL; otherwise resolve it through an API hop.
    pluginhttp::RequestSpec downloadReq;
    std::string dlUrlPath;
    // Optional HTTP Basic credentials for the file GET (webdav); templates.
    std::string dlUser, dlPass;
    std::string destDir, filenameTpl;
    // Bundle item fields: base URL and relative paths, installed under destDir/subdir.
    std::string bundleBasePath, bundleFilesPath, bundleSubdir;
    bool isBundle() const { return !bundleFilesPath.empty(); }
    // Optional sidecar written after a successful download; templates may use
    // {id}, {title}, {md5} (MD5 of the destination path).
    std::string sidecarPath, sidecarBody;
    // Both grants write the shared token file; device_code also shows a QR/code.
    std::string authType;  // "device_code" (default) or "password"
    pluginhttp::RequestSpec authReq, pollReq;
    std::string authCodePath, authVerifyPath, authDeviceCodePath;
    std::string authIntervalPath, authExpiresPath, authTokenPath, authErrorPath;

    bool hasDeviceCode() const { return authType == "device_code" && !authReq.url.empty() && !pollReq.url.empty(); }
    bool hasPasswordGrant() const { return authType == "password" && !authReq.url.empty(); }
  };

  struct Item {
    std::string title, author, id, url;
    std::string version;  // catalog version (tracksInstalls only)
    std::string status;   // computed install/update badge shown in the row value
    bool isDir = false;   // a container/folder (navigable), not a downloadable file
    // Bundle download only: base URL + relative file paths for this item.
    std::string base;
    std::vector<std::string> files;
  };

  struct ItemDetails {
    std::string description, author, repository;
    std::string detailsUrl, detailsFormat;
  };

  std::string manifestPath;  // empty while the picker is showing
  std::string catalogTitle;
  Manifest manifest;
  std::vector<PluginRef> installedPlugins;
  bool pluginHubAvailable = false;
  bool showPluginHubInstallRow = false;
  std::string downloadFailure;
  void noteFileFailure();
  bool rootMode = false;
  std::string pickerReturnName;  // plugin identity to reselect after leaving a catalog
  std::vector<Item> items;
  std::string renderedTitle;
  std::string token;
  pluginhttp::Headers config;  // {cfg.KEY} values
  std::string searchQuery;
  bool searchActive = false;
  bool listIndexLoaded = false;
  // Reuse browse TLS; release in the picker and before a single-file download.
  std::unique_ptr<freeink::SecureHttpClient> session;
  // XML-list folder navigation: current container URL and the trail back out.
  std::string browseCurrentUrl;
  std::vector<std::string> browseHistory;
  // Device-code sign-in state
  std::string authUserCode, authVerifyUrl, authDeviceCode;
  unsigned long authIntervalMs = 5000;
  unsigned long authDeadlineMs = 0;
  void enterPluginPicker();
  void enterCatalog();
  void exitCatalog();
  // Clear items, paging, list and search state.
  void resetBrowse();
  // JSON catalog with named lists and none picked yet.
  bool wantsListPicker() const;
  void openList(int index);
  bool loadManifest();
  bool loadBrowseListIndex(int& status);
  bool authorizeRequest(int& status, bool initial = false);
  bool saveToken(const std::string& value);
  // Show named lists when present, otherwise fetch the first page.
  void startBrowse() override;
  void retryBrowse() override;
  bool hasSearch() const override { return manifest.hasSearch(); }
  void performSearch(const std::string& query) override;
  void downloadFinished(bool cancelled) override;
  // Header label for the browsing screen (list title / search / page suffix).
  std::string browsingHeaderLabel() const;
  // JSON pagination adds rows before/after the current items.
  bool prevRowVisible() const;
  bool nextRowVisible() const;
  // Zero outside list states disables the base list protocol.
  int rowCount() const;
  int listCount() const override { return rowCount(); }
  // Row dispatch: pager rows page, picker rows pick, item rows open/download.
  void activateIndex(int index) override;
  void confirmUninstallPlugin(int pickerIndex);
  void onBackButton() override;
  MappedInputManager::Labels footerLabels() override;
  bool rowAt(int, XpUiCatalogRow&) const override;
  void prepareRows() override;
  const char* headerTitle() const override { return renderedTitle.c_str(); }
  const char* catalogText(uint32_t) const override;
  void paintCatalogResource(const XpUiCommand&) override;
  void catalogEffect(const XpUiEffect&) override;
  // Items (and the interaction table indexing them) are about to be replaced:
  // stop routing until the replacement is painted.
  void releaseRows();
  // Browse url/body with the selected browse list's overrides applied.
  const std::string& activeBrowseUrl() const;
  std::string_view activeBrowseOrigin() const;
  const std::string& activeBrowseBody() const;
  plugincatalogpaging::Paging browsePaging() const;
  void fetchPage(int newPage);
  // Read installed versions once per page, outside the render path.
  void computeInstallStatus();
  bool parseXmlList();
  bool parseUpdateFirstBrowseResponse(size_t pageOffset);
  bool parseBrowseResponse();
  void activateItem(int itemIndex);  // XML list: navigate into a folder, else show details/download
  bool loadItemDetails(int itemIndex, ItemDetails& details);
  void showItemDetails(int itemIndex);
  void downloadItem(int itemIndex);
  HttpDownloader::DownloadError downloadBundle(const Item& item);
  HttpDownloader::DownloadError downloadBook(const Item& item);
  void beginAuth();
  void pollAuth();
  // Load credentials and stream a JSON/XML browse response to the SD temp file.
  // Retries a password grant once on 401/403; displays failures and returns false.
  bool fetchBrowseResponse();
  int apiRequest(const pluginhttp::RequestSpec& req, String& out);
  struct Variables;
  struct DownloadCredentials {
    std::string user, password;
  };
  bool detailsRequest(std::string& url, std::string_view path, const Item& item) const;
  bool buildRequest(pluginhttp::RequestSpec& out, std::string_view url, const std::string& body,
                    const pluginhttp::Headers& headers, const Item* item = nullptr, std::string_view prefix = {},
                    bool poll = false, bool literalUrl = false, DownloadCredentials* credentials = nullptr) const;
  bool substituted(const std::string& tpl, std::string& out, const Item* item = nullptr, size_t limit = SIZE_MAX,
                   std::string_view md5 = {}, std::string_view dest = {}) const;
  // Where downloads land: a "dest_dir" in the plugin's config.json (its web
  // card can offer the setting), else the manifest's download.dest_dir.
  std::string downloadDir() const;
};
