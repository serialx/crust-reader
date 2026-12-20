#include "FontDownloadActivity.h"

#include <FontCacheManager.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Logging.h>
#include <Memory.h>
#include <WiFi.h>
#include <esp_rom_crc.h>

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstring>
#include <limits>
#include <numeric>

#include "CrossPointSettings.h"
#include "FontManifestReader.h"
#include "MappedInputManager.h"
#include "SdCardFontSystem.h"
#include "SilentRestart.h"
#include "activities/network/WifiSelectionActivity.h"
#include "activities/util/ConfirmationActivity.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "network/HttpDownloader.h"

namespace fui = freeink::ui;

FontDownloadActivity::FontDownloadActivity(GfxRenderer& renderer, MappedInputManager& mappedInput)
    : UpdateUiActivity("FontDownload", renderer, mappedInput, XP_UI_UPDATE_FONTS),
      fontInstaller_(sdFontSystem.registry()) {}

void FontDownloadActivity::activateIndex(const int index) {
  switch (phase()) {
    case GROUP_LIST:

      enterGroup(index);
      requestUpdate();
      return;
    case FAMILY_LIST:

      // Activation starts a download or opens the delete prompt; a lingering
      // flash would gray an unrelated row.

      activateFamilyRow(index);  // ends with requestUpdateAndWait itself
      return;
    case WIFI_SELECTION:
    case LOADING_MANIFEST:
    case DOWNLOADING:
    case COMPLETE:
    case ERROR:
      return;
  }
}

// --- Lifecycle ---

void FontDownloadActivity::onEnter() {
  UpdateUiActivity::onEnter();
  requestUpdate();
  WiFi.mode(WIFI_STA);
  startActivityForResult(
      std::make_unique<WifiSelectionActivity>(renderer, mappedInput, WifiSelectionActivity::PopupAfter::Cancel),
      [this](const ActivityResult& result) { onWifiSelectionComplete(!result.isCancelled); });
}

void FontDownloadActivity::onExit() {
  UpdateUiActivity::onExit();
  if (fontsSuspended_) {
    sdFontSystem.refreshRegistry();
    sdFontSystem.applyUiFont(renderer, SETTINGS.uiFontFamilyName);
  }

  if (WiFi.getMode() != WIFI_MODE_NULL) {
    WiFi.disconnect(false);
    delay(30);
    silentRestart();
  }
}

void FontDownloadActivity::onWifiSelectionComplete(const bool success) {
  if (!success) {
    const auto action = serviceResult(XP_UI_UPDATE_WIFI_RESULT, 0);
    performAction(static_cast<XpUiUpdateAction>(action), 0);
    return;
  }

  {
    notify(XP_UI_UPDATE_WIFI_RESULT, 1);
  }
  requestUpdateAndWait();

  if (!fetchAndParseManifest()) {
    // Drop whatever was parsed before the failure: it would otherwise sit in
    // the heap behind the error screen, and leave the retry path pointing at a
    // half-built family table.
    clearManifest();
    {
      notify(XP_UI_UPDATE_FONT_ERROR);
    }
    return;
  }

  if (!hasGroupScreen()) buildFilteredIndices(0);

  {
    rowsDirty_ = true;  // families_ just loaded
    if (hasGroupScreen()) {
      notify(XP_UI_UPDATE_MANIFEST, 1, 1);
    } else {
      notify(XP_UI_UPDATE_MANIFEST, 1, 0);
    }
  }
}

// --- Manifest fetching ---

void FontDownloadActivity::clearManifest() {
  ResourceLock resources(*this);
  // Swap rather than clear: clear() keeps the capacity, and this runs to hand
  // the heap back while the error screen is up. Reverse allocation order.
  std::vector<int>().swap(filteredIndices_);
  std::vector<ManifestFamily>().swap(families_);
  std::vector<StrRef>().swap(scriptGroupLabels_);
  files_.reset();
  fileEntryCount_ = 0;
  stringArena_.reset();
  arenaUsed_ = 0;
  arenaCapacity_ = 0;
}

void FontDownloadActivity::refreshFontRegistry() {
  RenderLock lock(*this);
  sdFontSystem.refreshRegistry();
  if (fontsSuspended_) {
    sdFontSystem.applyUiFont(renderer, SETTINGS.uiFontFamilyName);
    fontsSuspended_ = false;
  }
}

bool FontDownloadActivity::fetchAndParseManifest() {
  if (auto* fcm = renderer.getFontCacheManager()) {
    RenderLock lock(*this);
    fcm->releaseSdFontCaches();
  }
  // Rescan installed families before any TLS or JSON buffers exist. The rescan
  // frees and reallocates every registry entry, which fragments the heap if it
  // runs while the manifest DOM and the catalog arena are live.
  clearManifest();
  refreshFontRegistry();

  // Download manifest to a temp file on SD card to avoid holding both
  // TLS buffers and the full JSON string in RAM simultaneously.
  static constexpr const char* MANIFEST_TMP = "/fonts_manifest.tmp";

  if (ESP.getFreeHeap() < HttpDownloader::MIN_TLS_FREE_HEAP ||
      ESP.getMaxAllocHeap() < HttpDownloader::MIN_TLS_MAX_ALLOC) {
    LOG_ERR("FONT", "Low heap for manifest (%u free, %u max block)", ESP.getFreeHeap(), ESP.getMaxAllocHeap());
    errorMessage_ = tr(STR_MEMORY_ERROR);
    return false;
  }

  // No downgradeRedirectsToHttp here, unlike the font transfers below: this
  // response carries the crc32 values that are the only integrity anchor for
  // those plain-HTTP downloads.
  auto result = HttpDownloader::downloadToFile(FONT_MANIFEST_URL, MANIFEST_TMP, nullptr);
  if (result != HttpDownloader::OK) {
    LOG_ERR("FONT", "Failed to fetch manifest from %s", FONT_MANIFEST_URL);
    errorMessage_ = "Failed to fetch font list";
    Storage.remove(MANIFEST_TMP);
    return false;
  }

  // HTTP client is now closed — TLS buffers freed. Parse JSON from file.
  HalFile manifestFile;
  if (!Storage.openFileForRead("FONT", MANIFEST_TMP, manifestFile)) {
    LOG_ERR("FONT", "Failed to open temp manifest");
    Storage.remove(MANIFEST_TMP);
    errorMessage_ = "Failed to read font list";
    return false;
  }

  const bool parsed = parseManifest(manifestFile);
  manifestFile.close();
  Storage.remove(MANIFEST_TMP);
  if (!parsed) return false;

  ResourceLock resources(*this);
  checkInstalledFamilies();
  const size_t rowCapacity = std::max(families_.size() + 2, scriptGroupLabels_.size() + 1);
  rowLabels_.reserve(rowCapacity);
  rowItems_.reserve(rowCapacity);
  LOG_DBG("FONT", "Manifest loaded: %zu families, %zu script groups", families_.size(), scriptGroupLabels_.size());
  return true;
}

bool FontDownloadActivity::parseManifest(HalFile& manifestFile) {
  FontManifestReader doc(manifestFile);
  uint32_t version = 0;
  doc.number(doc.field(doc.root, "version"), version);
  if (!doc.good()) {
    errorMessage_ = tr(STR_INVALID_FONT_MANIFEST);
    return false;
  }
  if (version != FONTS_MANIFEST_VERSION) {
    errorMessage_ = "Unsupported manifest version";
    return false;
  }

  ResourceLock resources(*this);
  const auto url = doc.field(doc.root, "baseUrl");
  baseUrl_.resize(doc.string(url));
  doc.string(url, baseUrl_.data(), baseUrl_.size());
  downloadUrl_.reserve(baseUrl_.size() + 128);
  const auto groups = doc.field(doc.root, "scriptGroups");
  const auto families = doc.field(doc.root, "families");
  size_t arenaBytes = 1;
  auto countString = [&](const XpJsonSpan& value) {
    const size_t bytes = doc.string(value);
    if (bytes >= std::numeric_limits<uint32_t>::max() - arenaBytes) return false;
    arenaBytes += bytes + 1;
    return true;
  };

  size_t groupCount = 0;
  XpJsonSpan entry{};
  std::array<size_t, MAX_SCRIPT_GROUPS> tagOffsets{};
  for (size_t cursor = 0; groupCount < tagOffsets.size() && doc.next(groups, cursor, entry); ++groupCount) {
    const auto tag = doc.field(entry, "tag");
    tagOffsets[groupCount] = tag.begin;
    const auto label = doc.field(entry, "label");
    if (!doc.string(tag) || !doc.string(label) || !countString(label)) {
      errorMessage_ = tr(STR_INVALID_FONT_MANIFEST);
      return false;
    }
  }
  size_t manifestFamilyCount = 0;
  size_t manifestFileCount = 0;
  for (size_t cursor = 0; doc.next(families, cursor, entry); ++manifestFamilyCount) {
    if (!countString(doc.field(entry, "name")) || !countString(doc.field(entry, "description"))) {
      errorMessage_ = tr(STR_MEMORY_ERROR);
      return false;
    }
    const auto files = doc.field(entry, "files");
    XpJsonSpan file{};
    for (size_t f = 0; doc.next(files, f, file); ++manifestFileCount) {
      if (!countString(doc.field(file, "name"))) {
        errorMessage_ = tr(STR_MEMORY_ERROR);
        return false;
      }
    }
  }
  if (!doc.good()) {
    errorMessage_ = tr(STR_INVALID_FONT_MANIFEST);
    return false;
  }
  stringArena_ = makeUniqueNoThrow<char[]>(arenaBytes);
  files_ = makeUniqueNoThrow<ManifestFile[]>(manifestFileCount);
  if (!stringArena_ || !files_) {
    errorMessage_ = tr(STR_MEMORY_ERROR);
    return false;
  }
  stringArena_[0] = '\0';
  arenaUsed_ = 1;
  arenaCapacity_ = static_cast<uint32_t>(arenaBytes);
  bool overflow = false;
  auto intern = [&](const XpJsonSpan& value) -> StrRef {
    char* dest = stringArena_.get() + arenaUsed_;
    const size_t capacity = arenaCapacity_ - arenaUsed_;
    const size_t size = doc.string(value, dest, capacity ? capacity - 1 : 0);
    if (!size) return 0;
    if (size >= capacity) {
      overflow = true;
      return 0;
    }
    dest[size] = '\0';
    const auto offset = arenaUsed_;
    arenaUsed_ += static_cast<uint32_t>(size + 1);
    return offset;
  };

  scriptGroupLabels_.reserve(groupCount);
  for (size_t cursor = 0; scriptGroupLabels_.size() < groupCount && doc.next(groups, cursor, entry);) {
    scriptGroupLabels_.push_back(intern(doc.field(entry, "label")));
  }
  families_.reserve(manifestFamilyCount);
  filteredIndices_.reserve(manifestFamilyCount);
  for (size_t cursor = 0; doc.next(families, cursor, entry);) {
    ManifestFamily family;
    family.name = intern(doc.field(entry, "name"));
    family.description = intern(doc.field(entry, "description"));
    const auto scripts = doc.field(entry, "scripts");
    XpJsonSpan script{};
    for (size_t i = 0; doc.next(scripts, i, script);) {
      const auto end = tagOffsets.begin() + groupCount;
      const auto match =
          std::find_if(tagOffsets.begin(), end, [&](size_t offset) { return doc.equalsTag(script, offset); });
      if (match != end) family.scriptMask |= uint32_t{1} << (match - tagOffsets.begin());
    }

    family.fileStart = fileEntryCount_;
    const auto fileArray = doc.field(entry, "files");
    XpJsonSpan fileRow{};
    for (size_t i = 0; doc.next(fileArray, i, fileRow);) {
      ManifestFile file;
      file.name = intern(doc.field(fileRow, "name"));
      doc.number(doc.field(fileRow, "size"), file.size);
      if (!doc.number(doc.field(fileRow, "crc32"), file.crc32) || fileEntryCount_ >= manifestFileCount) {
        errorMessage_ = tr(STR_INVALID_FONT_MANIFEST);
        return false;
      }
      family.totalSize += file.size;
      files_[fileEntryCount_++] = file;
    }
    family.fileCount = fileEntryCount_ - family.fileStart;

    families_.push_back(family);
  }
  if (overflow || !doc.good() || families_.size() != manifestFamilyCount || fileEntryCount_ != manifestFileCount) {
    errorMessage_ = tr(STR_INVALID_FONT_MANIFEST);
    return false;
  }
  return true;
}

void FontDownloadActivity::checkInstalledFamilies() {
  for (auto& family : families_) {
    family.installed = fontInstaller_.isFamilyInstalled(str(family.name));

    // Detect updates by comparing manifest file sizes with files on disk.
    // Not a checksum, but a size mismatch reliably indicates a rebuild in practice.
    if (family.installed) {
      for (uint32_t i = 0; i < family.fileCount; i++) {
        const ManifestFile& file = files_[family.fileStart + i];
        char path[128];
        fontInstaller_.buildFontPath(str(family.name), str(file.name), path, sizeof(path));
        HalFile f;
        if (Storage.openFileForRead("FONT", path, f)) {
          size_t actual = f.fileSize();
          f.close();
          if (actual != file.size) {
            family.hasUpdate = true;
            break;
          }
        } else {
          // File missing on disk but family dir exists — treat as update
          family.hasUpdate = true;
          break;
        }
      }
    }
  }
}

// --- Download ---

void FontDownloadActivity::downloadAll() {
  transferCancel = false;
  for (const int familyIndex : filteredIndices_) {
    if (families_[familyIndex].installed) continue;
    downloadFamily(families_[familyIndex]);
    if (phase() == ERROR || transferCancel) return;
  }

  {
    rowsDirty_ = true;
    notify(XP_UI_UPDATE_FONT_DONE);
  }
}

void FontDownloadActivity::updateAll() {
  transferCancel = false;
  for (const int familyIndex : filteredIndices_) {
    if (!families_[familyIndex].hasUpdate) continue;
    downloadFamily(families_[familyIndex]);
    if (phase() == ERROR || transferCancel) return;
  }

  {
    rowsDirty_ = true;
    notify(XP_UI_UPDATE_FONT_DONE);
  }
}

bool FontDownloadActivity::showDownloadAllRow() const {
  return std::any_of(filteredIndices_.begin(), filteredIndices_.end(),
                     [&](int familyIndex) { return !families_[familyIndex].installed; });
}

bool FontDownloadActivity::showUpdateAllRow() const {
  return std::any_of(filteredIndices_.begin(), filteredIndices_.end(),
                     [&](int familyIndex) { return families_[familyIndex].hasUpdate; });
}

int FontDownloadActivity::specialRowCount() const {
  return (showDownloadAllRow() ? 1 : 0) + (showUpdateAllRow() ? 1 : 0);
}

bool FontDownloadActivity::isDownloadAllRow(int index) const { return showDownloadAllRow() && index == 0; }

bool FontDownloadActivity::isUpdateAllRow(int index) const {
  return showUpdateAllRow() && index == (showDownloadAllRow() ? 1 : 0);
}

int FontDownloadActivity::listItemCount() const {
  return filteredIndices_.empty() ? 0 : static_cast<int>(filteredIndices_.size()) + specialRowCount();
}

int FontDownloadActivity::listCount() const {
  switch (phase()) {
    case GROUP_LIST:
      return groupListItemCount();
    case FAMILY_LIST:
      return listItemCount();
    case WIFI_SELECTION:
    case LOADING_MANIFEST:
    case DOWNLOADING:
    case COMPLETE:
    case ERROR:
      return 0;
  }
  return 0;
}

int FontDownloadActivity::familyIndexFromList(const int listIndex) const {
  const int filteredIndex = listIndex - specialRowCount();
  if (filteredIndex < 0 || filteredIndex >= static_cast<int>(filteredIndices_.size())) return -1;
  return filteredIndices_[filteredIndex];
}

int FontDownloadActivity::groupMemberCount(const int scriptGroupIndex) const {
  if (scriptGroupIndex < 0 || scriptGroupIndex >= static_cast<int>(scriptGroupLabels_.size())) return 0;
  const uint32_t groupBit = uint32_t{1} << scriptGroupIndex;
  return static_cast<int>(std::count_if(families_.begin(), families_.end(),
                                        [&](const auto& family) { return (family.scriptMask & groupBit) != 0; }));
}

void FontDownloadActivity::buildFilteredIndices(const int groupListIndex) {
  ResourceLock resources(*this);
  filteredIndices_.clear();
  filteredIndices_.reserve(families_.size());
  filteredIndices_.resize(families_.size());
  std::iota(filteredIndices_.begin(), filteredIndices_.end(), 0);
  if (groupListIndex <= 0) return;

  const uint32_t groupBit = uint32_t{1} << (groupListIndex - 1);
  std::erase_if(filteredIndices_, [&](int familyIndex) { return !(families_[familyIndex].scriptMask & groupBit); });
}

void FontDownloadActivity::enterGroup(const int groupListIndex) {
  ResourceLock resources(*this);
  if (rustSceneRejected()) {
    requestUpdate();
    return;
  }
  closeRouting();
  buildFilteredIndices(groupListIndex);
  {
    notify(XP_UI_UPDATE_GROUP);
    rowsDirty_ = true;
  }
}

size_t FontDownloadActivity::totalDownloadSize() const {
  return std::accumulate(filteredIndices_.begin(), filteredIndices_.end(), size_t{0}, [&](size_t sum, int familyIndex) {
    return sum + (!families_[familyIndex].installed ? families_[familyIndex].totalSize : 0);
  });
}

size_t FontDownloadActivity::totalUpdateSize() const {
  return std::accumulate(filteredIndices_.begin(), filteredIndices_.end(), size_t{0}, [&](size_t sum, int familyIndex) {
    return sum + (families_[familyIndex].hasUpdate ? families_[familyIndex].totalSize : 0);
  });
}

// Standard CRC32 matching zlib/Python zlib.crc32().
bool FontDownloadActivity::computeFileCrc32(const char* path, uint32_t& outCrc) {
  HalFile f;
  if (!Storage.openFileForRead("FONT", path, f)) {
    return false;
  }
  constexpr size_t BUF_SIZE = 128;
  uint8_t buf[BUF_SIZE];
  uint32_t crc = 0;
  while (f.available()) {
    const int n = f.read(buf, BUF_SIZE);
    if (n <= 0) break;
    crc = esp_rom_crc32_le(crc, buf, static_cast<uint32_t>(n));
  }
  outCrc = crc;
  return true;
}

void FontDownloadActivity::suspendFontsForMutation(const char* name) {
  if (fontsSuspended_ ||
      (strcasecmp(name, SETTINGS.uiFontFamilyName) != 0 && strcasecmp(name, SETTINGS.sdFontFamilyName) != 0))
    return;
  RenderLock lock(*this);
  sdFontSystem.releaseForStorage(renderer);
  fontsSuspended_ = true;
}

void FontDownloadActivity::downloadFamily(ManifestFamily& family) {
  {
    notify(XP_UI_UPDATE_FONT_BEGIN, static_cast<uint32_t>(&family - families_.data()));
    transferCancel = false;
  }
  requestUpdateAndWait();

  // Rebuildable SD-font caches (glyph/kern arenas, CJK fallback tables) can
  // hold tens of KB the TLS session needs; release them up front rather than
  // starving the transfer. They repopulate on demand after the download.
  if (auto* fcm = renderer.getFontCacheManager()) {
    RenderLock lock(*this);
    fcm->releaseSdFontCaches();
    LOG_DBG("FONT", "Free heap after SD font cache release: %d bytes", ESP.getFreeHeap());
  }

  suspendFontsForMutation(str(family.name));

  // Check before touching the family directory so a failed update leaves the
  // installed family unchanged.
  if (ESP.getFreeHeap() < HttpDownloader::MIN_TLS_FREE_HEAP ||
      ESP.getMaxAllocHeap() < HttpDownloader::MIN_TLS_MAX_ALLOC) {
    LOG_ERR("FONT", "Low heap for download (%u free, %u max block)", ESP.getFreeHeap(), ESP.getMaxAllocHeap());
    RenderLock lock(*this);
    notify(XP_UI_UPDATE_FONT_ERROR);
    errorMessage_ = tr(STR_MEMORY_ERROR);
    return;
  }

  if (!fontInstaller_.ensureFamilyDir(str(family.name))) {
    RenderLock lock(*this);
    notify(XP_UI_UPDATE_FONT_ERROR);
    errorMessage_ = "Failed to create font directory";
    return;
  }

  for (uint32_t i = 0; i < family.fileCount; i++) {
    const ManifestFile& file = files_[family.fileStart + i];

    {
      notify(XP_UI_UPDATE_FONT_FILE, file.size);
    }
    requestUpdateAndWait();

    char destPath[128];
    fontInstaller_.buildFontPath(str(family.name), str(file.name), destPath, sizeof(destPath));

    downloadUrl_.assign(baseUrl_).append(str(file.name));

    auto result = HttpDownloader::downloadToFile(
        downloadUrl_, destPath,
        [this](size_t downloaded, size_t total) {
          notify(XP_UI_UPDATE_PROGRESS, downloaded, total);
          mappedInput.update(true);
          const bool back = mappedInput.isPressed(MappedInputManager::Button::Back) ||
                            mappedInput.wasPressed(MappedInputManager::Button::Back);
          const bool home = mappedInput.wasHomeGesture();
          notify(XP_UI_UPDATE_TRANSFER_INPUT, back, home);
          {
            ModelLock lock(*this);
            transferCancel = model.cancel_requested != 0;
          }
          requestUpdate(true);
        },
        // Bulk font transfers follow GitHub's release-asset redirect over plain
        // HTTP: the CRC check below (manifest fetched over TLS) covers
        // integrity, and skipping the second TLS session keeps the C3 heap out
        // of MEMORY_E territory.
        &transferCancel, "", "", /*headers=*/{}, /*downgradeRedirectsToHttp=*/true);

    if (result == HttpDownloader::ABORTED) {
      fontInstaller_.deleteFamily(str(family.name));
      setFamilyStatus(family, false, false);
      if (serviceResult(XP_UI_UPDATE_FONT_ABORTED) == XP_UI_UPDATE_HOME) {
        onGoHome();
        return;
      }
      rowsDirty_ = true;  // installed/hasUpdate just changed above
      return;
    }

    if (result != HttpDownloader::OK) {
      LOG_ERR("FONT", "Download failed: %s (%d)", str(file.name), result);
      fontInstaller_.deleteFamily(str(family.name));
      setFamilyStatus(family, false, false);
      RenderLock lock(*this);
      notify(XP_UI_UPDATE_FONT_ERROR);
      errorMessage_ = std::string("Download failed: ") + str(file.name);
      return;
    }

    uint32_t actualCrc = 0;
    if (!computeFileCrc32(destPath, actualCrc)) {
      LOG_ERR("FONT", "Failed to open file for CRC check: %s", destPath);
      fontInstaller_.deleteFamily(str(family.name));
      setFamilyStatus(family, false, false);
      RenderLock lock(*this);
      notify(XP_UI_UPDATE_FONT_ERROR);
      errorMessage_ = std::string("Failed to compute checksum: ") + str(file.name);
      return;
    }
    if (actualCrc != file.crc32) {
      LOG_ERR("FONT", "CRC32 mismatch for %s: got %08x expected %08x", str(file.name), actualCrc, file.crc32);
      fontInstaller_.deleteFamily(str(family.name));
      setFamilyStatus(family, false, false);
      RenderLock lock(*this);
      notify(XP_UI_UPDATE_FONT_ERROR);
      errorMessage_ = std::string("Checksum mismatch: ") + str(file.name);
      return;
    }
    LOG_DBG("FONT", "Downloaded %s (size=%u crc32=%08x)", str(file.name), file.size, actualCrc);

    if (!fontInstaller_.validateCpfontFile(destPath)) {
      LOG_ERR("FONT", "Invalid .cpfont: %s", destPath);
      fontInstaller_.deleteFamily(str(family.name));
      setFamilyStatus(family, false, false);
      RenderLock lock(*this);
      notify(XP_UI_UPDATE_FONT_ERROR);
      errorMessage_ = std::string("Invalid font file: ") + str(file.name);
      return;
    }
    notify(XP_UI_UPDATE_FONT_FILE_DONE);
  }

  refreshFontRegistry();
  setFamilyStatus(family, true, false);

  {
    rowsDirty_ = true;
    notify(XP_UI_UPDATE_FONT_DONE);
  }
}

void FontDownloadActivity::promptDeleteFamily(const int index) {
  const int pendingDeleteFamilyIndex = familyIndexFromList(index);
  if (pendingDeleteFamilyIndex < 0 || pendingDeleteFamilyIndex >= static_cast<int>(families_.size())) {
    return;
  }

  std::string heading = tr(STR_DELETE);
  const auto& family = families_[pendingDeleteFamilyIndex];
  std::string body = str(family.name);
  startActivityForResult(std::make_unique<ConfirmationActivity>(renderer, mappedInput, heading, body),
                         [this](const ActivityResult& result) { onDeleteConfirmationResult(result); });
}

void FontDownloadActivity::onDeleteConfirmationResult(const ActivityResult& result) {
  if (result.isCancelled) {
    requestUpdate();
    return;
  }

  const int familyIndex = familyIndexFromList(selectedIndex());
  if (familyIndex < 0) {
    requestUpdate();
    return;
  }
  auto& family = families_[familyIndex];

  suspendFontsForMutation(str(family.name));
  if (fontInstaller_.deleteFamily(str(family.name)) != FontInstaller::Error::OK) {
    RenderLock lock(*this);
    notify(XP_UI_UPDATE_FONT_ERROR);
    errorMessage_ = "Failed to delete font";
  } else {
    refreshFontRegistry();
    setFamilyStatus(family, false, false);
    // Unlike the other family_ mutations, this one stays in FAMILY_LIST (no
    // phase() transition to hang the rebuild off), so it must set the flag
    // directly.
    rowsDirty_ = true;
  }

  requestUpdate();
}

void FontDownloadActivity::activateFamilyRow(const int index) {
  if (filteredIndices_.empty()) return;
  if (isDownloadAllRow(index)) {
    const auto count = std::accumulate(
        filteredIndices_.begin(), filteredIndices_.end(), uint32_t{0}, [&](uint32_t sum, int familyIndex) {
          return sum + (!families_[familyIndex].installed ? families_[familyIndex].fileCount : 0);
        });
    notify(XP_UI_UPDATE_FONT_BATCH, count);
    downloadAll();
  } else if (isUpdateAllRow(index)) {
    const auto count = std::accumulate(
        filteredIndices_.begin(), filteredIndices_.end(), uint32_t{0}, [&](uint32_t sum, int familyIndex) {
          return sum + (families_[familyIndex].hasUpdate ? families_[familyIndex].fileCount : 0);
        });
    notify(XP_UI_UPDATE_FONT_BATCH, count);
    updateAll();
  } else {
    // The special rows disappear when a download starts, so a stale selection
    // can map past the family table.
    const int familyIndex = familyIndexFromList(index);
    if (familyIndex < 0 || familyIndex >= static_cast<int>(families_.size())) return;
    auto& family = families_[familyIndex];
    if (!family.installed || family.hasUpdate) {
      notify(XP_UI_UPDATE_FONT_BATCH, family.fileCount);
      downloadFamily(family);
    } else {
      promptDeleteFamily(index);
      return;
    }
  }
  requestUpdateAndWait();
}

void FontDownloadActivity::rebuildRowItems() {
  switch (painting.phase) {
    case GROUP_LIST:
      rebuildGroupRowItems();
      return;
    case FAMILY_LIST:
      rebuildFamilyRowItems();
      return;
    case WIFI_SELECTION:
    case LOADING_MANIFEST:
    case DOWNLOADING:
    case COMPLETE:
    case ERROR:
      rowLabels_.clear();
      rowItems_.clear();
      return;
  }
}

void FontDownloadActivity::rebuildGroupRowItems() {
  const int listSize = groupListItemCount();
  rowLabels_.assign(listSize, std::string());
  rowItems_.clear();
  rowItems_.reserve(listSize);
  for (int rowIndex = 0; rowIndex < listSize; rowIndex++) {
    fui::ListItem item;
    item.label = rowIndex == 0 ? tr(STR_ALL_FONTS) : str(scriptGroupLabels_[rowIndex - 1]);
    const int memberCount = rowIndex == 0 ? static_cast<int>(families_.size()) : groupMemberCount(rowIndex - 1);
    rowLabels_[rowIndex] = std::to_string(memberCount);
    item.value = rowLabels_[rowIndex].c_str();
    item.actionValue = static_cast<int16_t>(rowIndex);
    rowItems_.push_back(item);
  }
}

void FontDownloadActivity::rebuildFamilyRowItems() {
  const int listSize = listItemCount();
  rowLabels_.assign(listSize, std::string());
  rowItems_.clear();
  rowItems_.reserve(listSize);
  for (int i = 0; i < listSize; i++) {
    fui::ListItem item;
    if (isDownloadAllRow(i)) {
      rowLabels_[i] = std::string(tr(STR_DOWNLOAD_ALL)) + " (" + formatSize(totalDownloadSize()) + ")";
      item.label = rowLabels_[i].c_str();
    } else if (isUpdateAllRow(i)) {
      rowLabels_[i] = std::string(tr(STR_UPDATE_ALL)) + " (" + formatSize(totalUpdateSize()) + ")";
      item.label = rowLabels_[i].c_str();
    } else {
      const auto& family = families_[familyIndexFromList(i)];
      item.label = str(family.name);
      if (family.description != 0) item.subtitle = str(family.description);
      if (family.hasUpdate) {
        item.value = tr(STR_UPDATE_AVAILABLE);
      } else if (family.installed) {
        item.value = tr(STR_INSTALLED);
      }
    }
    item.actionValue = static_cast<int16_t>(i);
    rowItems_.push_back(item);
  }
}

std::string FontDownloadActivity::formatSize(size_t bytes) {
  char buf[32];
  if (bytes >= 1024 * 1024) {
    snprintf(buf, sizeof(buf), "%.1f MB", static_cast<double>(bytes) / (1024.0 * 1024.0));
  } else if (bytes >= 1024) {
    snprintf(buf, sizeof(buf), "%.0f KB", static_cast<double>(bytes) / 1024.0);
  } else {
    snprintf(buf, sizeof(buf), "%zu B", bytes);
  }
  return buf;
}

void FontDownloadActivity::performAction(XpUiUpdateAction action, int32_t value) {
  switch (action) {
    case XP_UI_UPDATE_FINISH:
      finish();
      break;
    case XP_UI_UPDATE_ENTER_GROUP:
      activateIndex(value);
      break;
    case XP_UI_UPDATE_FONT_ACTIVATE:
      activateIndex(value);
      break;
    case XP_UI_UPDATE_FONT_RETRY:
      if (value >= 0 && value < static_cast<int>(families_.size())) {
        downloadFamily(families_[value]);
        requestUpdateAndWait();
      }
      break;
    case XP_UI_UPDATE_FONT_MANIFEST_RETRY:
      onWifiSelectionComplete(true);
      requestUpdate();
      break;
    default:
      break;
  }
}
void FontDownloadActivity::prepareRows() {
  if (painting.phase != GROUP_LIST && painting.phase != FAMILY_LIST) {
    cachedPhase = painting.phase;
    return;
  }
  if (rowsDirty_.exchange(false) || cachedPhase != painting.phase) {
    rebuildRowItems();
    cachedPhase = painting.phase;
  }
}
bool FontDownloadActivity::row(uint16_t index, XpUiSettingsRow& out) const {
  if (index >= rowItems_.size()) return false;
  const auto& value = rowItems_[index];
  out = {value.label, value.subtitle, value.value, 0, 0, 0, 1, 0};
  return true;
}
const char* FontDownloadActivity::headerSubtitle() const {
  if (painting.phase != FAMILY_LIST || !hasGroupScreen()) return nullptr;
  const int group = painting.groups.selected - 1;
  return group >= 0 && group < static_cast<int>(scriptGroupLabels_.size()) ? str(scriptGroupLabels_[group])
                                                                           : tr(STR_ALL_FONTS);
}
const char* FontDownloadActivity::fontConfirmLabel() const {
  const int index = paintedSelectedIndex();
  if (filteredIndices_.empty()) return "";
  if (isUpdateAllRow(index)) return tr(STR_UPDATE);
  if (!isDownloadAllRow(index)) {
    const int family = familyIndexFromList(index);
    if (family >= 0 && families_[family].installed && !families_[family].hasUpdate) return tr(STR_DELETE);
  }
  return tr(STR_DOWNLOAD);
}
void FontDownloadActivity::prepareText() {
  if (painting.phase != DOWNLOADING) return;
  if (painting.family_index < 0 || painting.family_index >= static_cast<int>(families_.size())) return;
  statusText = std::string(tr(STR_DOWNLOADING)) + " " + str(families_[painting.family_index].name) + " (" +
               std::to_string(painting.file_index + 1) + "/" + std::to_string(painting.file_count) + ")";
}
const char* FontDownloadActivity::dynamicText(uint32_t handle) const {
  switch (handle) {
    case 0x40000013:
      return errorMessage_.c_str();
    case 0x40000017:
      return statusText.c_str();
    default:
      return "";
  }
}

void FontDownloadActivity::setFamilyStatus(ManifestFamily& family, bool installed, bool update) {
  ResourceLock resources(*this);
  family.installed = installed;
  family.hasUpdate = update;
  rowsDirty_ = true;
}
void FontDownloadActivity::releaseText() { std::string().swap(statusText); }
