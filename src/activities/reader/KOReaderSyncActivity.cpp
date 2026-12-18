#include "KOReaderSyncActivity.h"

#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Logging.h>
#include <TrustedTime.h>
#include <WiFi.h>
#include <esp_wifi.h>

#include <algorithm>

#include "KOReaderCredentialStore.h"
#include "KOReaderDocumentId.h"
#include "MappedInputManager.h"
#include "ReaderUtils.h"
#include "SilentRestart.h"
#include "SyncBridge.h"
#include "activities/ActivityManager.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "network/WifiPowerSaveGuard.h"
#include "sync/SyncEngine.h"
#include "util/PluginHttp.h"

namespace {
std::string calculateDocumentHashForMethod(const std::string& path, const DocumentMatchMethod method) {
  return method == DocumentMatchMethod::FILENAME ? KOReaderDocumentId::calculateFromFilename(path)
                                                 : KOReaderDocumentId::calculate(path);
}

DocumentMatchMethod alternateMatchMethod(const DocumentMatchMethod method) {
  return method == DocumentMatchMethod::FILENAME ? DocumentMatchMethod::BINARY : DocumentMatchMethod::FILENAME;
}

const char* matchMethodName(const DocumentMatchMethod method) {
  return method == DocumentMatchMethod::FILENAME ? "filename" : "binary";
}

}  // namespace

KOReaderSyncActivity::KOReaderSyncActivity(GfxRenderer& renderer, MappedInputManager& input, const std::string& path,
                                           CrossPointPosition position, SavedProgressPosition koPosition,
                                           std::string chapter, bool plugin)
    : KOReaderUiActivity("KOReaderSync", renderer, input, XP_KO_SYNC),
      epubPath(path),
      localChapterName(std::move(chapter)),
      localPosition(position),
      localProgress(std::move(koPosition)) {
  model.plugin = plugin;
}

void KOReaderSyncActivity::ensureEpubLoaded() {
  if (loadAttempted) return;
  loadAttempted = true;
  LOG_DBG("KOSync", "Loading epub for progress mapping (heap: %u)", (unsigned)ESP.getFreeHeap());
  auto loaded = std::make_shared<Epub>(epubPath, "/.crosspoint");
  loaded->setupCacheDir();
  const auto text = [](const std::string& value) -> XpAppText {
    return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
  };
  XpSyncBookView view{};
  syncBook.reset(xp_sync_book_open(text(epubPath), text(loaded->getCachePath()), &view));
  if (!syncBook) {
    LOG_ERR("KOSync", "Failed to load epub for progress mapping");
    return;
  }
  loaded->borrowForSync(syncBook.get(), view);
  title = view.title;
  author = view.author;
  {
    ModelLock lock(*this);
    epub.swap(loaded);
  }
  LOG_DBG("KOSync", "Epub loaded (heap: %u)", (unsigned)ESP.getFreeHeap());
}
void KOReaderSyncActivity::releaseEpub() {
  std::shared_ptr<Epub> released;
  {
    ModelLock lock(*this);
    released.swap(epub);
  }
  released.reset();
  syncBook.reset();
}
XpKoOptions KOReaderSyncActivity::options() const {
  return {localProgress.percentage,
          static_cast<uint8_t>(KOREADER_STORE.getSyncBehavior() == KOReaderSyncBehavior::SMART),
          KOREADER_STORE.getSyncClippings(),
          KOREADER_STORE.supportsRichProgress(),
          KOREADER_STORE.getSendMetadata(),
          KOREADER_STORE.supportsExtendedMetadata(),
          0,
          {0, 0}};
}
XpKoUpload KOReaderSyncActivity::uploadRecord() const {
  return {syncSpan(epubPath),
          localPosition.spineIndex,
          localPosition.pageNumber,
          localPosition.totalPages,
          localPosition.paragraphIndex,
          localPosition.hasParagraphIndex,
          [](void* context, const XpSyncRich* rich, const XpSyncSpan* filename) -> void* {
            auto& self = *static_cast<KOReaderSyncActivity*>(context);
            self.scratch = {};
            self.scratch.document = self.documentHash;
            self.scratch.progress = self.localProgress.xpath;
            self.scratch.percentage = self.localProgress.percentage;
            if (rich) {
              KOReaderRichPosition position;
              position.pctQ = rich->pct;
              position.spineIndex = rich->spine;
              position.pageNumber = rich->page;
              position.totalPages = rich->pages;
              if (rich->has_paragraph) position.paragraphIndex = rich->paragraph;
              position.xpath = self.localProgress.xpath;
              self.scratch.position = std::move(position);
            }
            if (!filename) return nullptr;
            self.ensureEpubLoaded();
            KOReaderMetadata meta;
            meta.filename.assign(reinterpret_cast<const char*>(filename->data), filename->len);
            if (self.epub) {
              meta.title.assign(reinterpret_cast<const char*>(self.title.data), self.title.len);
              meta.authors.assign(reinterpret_cast<const char*>(self.author.data), self.author.len);
            } else {
              LOG_ERR("KOSync", "Epub unavailable for metadata; sending filename only");
            }
            self.scratch.metadata = std::move(meta);
            return self.syncBook.get();
          },
          [](void* context, const XpKoMetadata* fields) {
            if (!fields) {
              LOG_DBG("KOSync", "Could not read extended EPUB metadata; sending core metadata only");
              return;
            }
            auto& meta = *static_cast<KOReaderSyncActivity*>(context)->scratch.metadata;
            meta.isbn.assign(reinterpret_cast<const char*>(fields->isbn.data), fields->isbn.len);
            meta.asin.assign(reinterpret_cast<const char*>(fields->asin.data), fields->asin.len);
            meta.series.assign(reinterpret_cast<const char*>(fields->series.data), fields->series.len);
            if (fields->has_index) meta.seriesIndex = fields->index;
          },
          [](void* context) {
            auto& self = *static_cast<KOReaderSyncActivity*>(context);
            Storage.readFileToString("KOSync", self.epubPath + ".meta.json", 2 * 1024,
                                     self.scratch.metadata->extraJson);
          }};
}
void KOReaderSyncActivity::returnToReader() { activityManager.goToReader(epubPath); }
void KOReaderSyncActivity::performSync() {
  RunGuard guard(runActive);
  if (!guard) return;
  WifiPowerSaveGuard psGuard;
  const auto config = options();
  const XpKoServices services{this, &KOReaderSyncActivity::service};
  const XpKoProgress progress{
      uploadRecord(),
      [](void* context, uint8_t alternate, XpKoRecords* out) {
        const auto& self = *static_cast<KOReaderSyncActivity*>(context);
        const auto record = [](const KOReaderProgress& value) {
          XpKoRecord row{};
          row.path = syncSpan(value.progress);
          row.percentage = value.percentage;
          if (value.position) {
            const auto& rich = *value.position;
            row.has_rich = 1;
            row.rich_path = syncSpan(rich.xpath);
            row.rich = {rich.pctQ,
                        rich.spineIndex,
                        rich.pageNumber,
                        rich.totalPages,
                        rich.paragraphIndex.value_or(0),
                        rich.paragraphIndex.has_value()};
          }
          return row;
        };
        out->book = self.syncBook.get();
        out->local = syncPosition(self.localPosition);
        out->primary = record(self.remoteProgress);
        if (alternate) out->alternate = record(self.scratch);
      },
      [](void* context, uint8_t compared, uint8_t useAlternate, const XpSyncPosition* position) {
        auto& self = *static_cast<KOReaderSyncActivity*>(context);
        self.remotePosition = syncPosition(*position);
        if (useAlternate) {
          self.remoteProgress = std::move(self.scratch);
          LOG_DBG("KOSync", "Selected alternate remote record after mapped-position comparison");
        } else if (compared) {
          LOG_DBG("KOSync", "Kept primary remote record after mapped-position comparison");
        }
      }};
  xp_ui_koreader_sync(XP_KO_RUN, model.plugin, &config, &services, &progress);
  [[maybe_unused]] KOReaderProgress released = std::move(scratch);
}
void KOReaderSyncActivity::performUpload() {
  RunGuard guard(runActive);
  if (!guard) return;
  const auto config = options();
  const XpKoServices services{this, &KOReaderSyncActivity::service};
  const auto upload = uploadRecord();
  xp_ui_koreader_upload(&config, &services, &upload);
  [[maybe_unused]] KOReaderProgress released = std::move(scratch);
}
void KOReaderSyncActivity::startUpload() {
  if (documentHash.empty()) documentHash = calculateDocumentHashForMethod(epubPath, KOREADER_STORE.getMatchMethod());
  performUpload();
}
XpKoNext KOReaderSyncActivity::syncEvent(XpKoEvent event) {
  const XpKoServices services{this, &KOReaderSyncActivity::service};
  const auto next = static_cast<XpKoNext>(xp_ui_koreader_sync(event, model.plugin, nullptr, &services, nullptr));
  if (next == XP_KO_START_SYNC) performSync();
  return next;
}
void KOReaderSyncActivity::onEnter() {
  Activity::onEnter();
  if (syncEvent(XP_KO_ENTER) == XP_KO_WAIT_WIFI) {
    resultHandler = [this](const ActivityResult& result) {
      syncEvent(result.isCancelled ? XP_KO_CANCELLED : XP_KO_CONNECTED);
    };
  }
}
void KOReaderSyncActivity::onExit() {
  KOReaderUiActivity::onExit();
  if (model.wifi_activated) {
    WiFi.disconnect(false);
    delay(30);
    silentRestartToReader();
  }
}
void KOReaderSyncActivity::performEffect(const XpUiEffect& effect) {
  switch (effect.kind) {
    case XP_UI_CANCEL:
      returnToReader();
      break;
    case XP_UI_ACTIVATE:
      switch (effect.value) {
        case 0: {
          RunGuard guard(runActive);
          if (!guard) return;
          const XpKoServices services{this, &KOReaderSyncActivity::service};
          const auto position = syncPosition(remotePosition);
          xp_ui_koreader_save(&services, syncSpan(epub->getCachePath()), &position);
          break;
        }
        case 1:
          performUpload();
          break;
        case 2:
          startUpload();
          break;
      }
      break;
    default:
      break;
  }
}
uint32_t KOReaderSyncActivity::service(void* context, uint32_t operation, uint32_t a, uint32_t b) {
  return static_cast<KOReaderSyncActivity*>(context)->service(static_cast<XpKoOperation>(operation), a, b);
}
uint32_t KOReaderSyncActivity::service(XpKoOperation operation, uint32_t a, uint32_t b) {
  switch (operation) {
    case XP_KO_INITIALIZE:
      ReaderUtils::applyOrientation(renderer, SETTINGS.orientation);
      if (!initializeUi()) return XP_KO_INIT_FAILED;
#ifdef CROSSPOINT_UI_ORACLE
      if (oracleFreeze) {
        requestUpdate();
        return XP_KO_FROZEN;
      }
#endif
      model.smart = KOREADER_STORE.getSyncBehavior() == KOReaderSyncBehavior::SMART;
      return XP_KO_READY;
    case XP_KO_HAS_CREDENTIALS:
      return KOREADER_STORE.hasCredentials();
    case XP_KO_ACTIVATE_WIFI:
      model.wifi_activated = 1;
      if (WiFi.status() == WL_CONNECTED) {
        LOG_DBG("KOSync", "Already connected to WiFi");
        return 1;
      }
      LOG_DBG("KOSync", "Launching WifiSelectionActivity...");
      return 0;
    case XP_KO_DISABLE_SLEEP:
      LOG_DBG("KOSync", "WiFi connected, starting sync");
      WiFi.setSleep(false);
      LOG_DBG("KOSync", "WiFi sleep disabled for sync");
      return 0;
    case XP_KO_PLUGIN_PROGRESS:
      publish(XP_KO_SYNCING, XP_KO_SERVICE_ERROR, 0, tr(STR_SYNC_PROGRESS));
      return 0;
    case XP_KO_JOIN_FAILED:
      LOG_DBG("KOSync", "WiFi connection failed, exiting");
      return 0;
    case XP_KO_PUBLISH:
      publish(static_cast<XpKoPhase>(a), static_cast<XpKoMessage>(b & 255), b >> 16,
              KOReaderSyncClient::errorString(static_cast<KOReaderSyncClient::Error>((b >> 8) & 255)));
      return 0;
    case XP_KO_REPAINT:
      if (a == 2)
        requestUpdateAndWait();
      else
        requestUpdate(a != 0);
      return 0;
    case XP_KO_MARK_RETURN:
      markReturn();
      return 0;
    case XP_KO_RETURN_READER:
      returnToReader();
      return 0;
    case XP_KO_HASH_PRIMARY:
      documentHash = calculateDocumentHashForMethod(epubPath, KOREADER_STORE.getMatchMethod());
      if (documentHash.empty()) return 0;
      LOG_DBG("KOSync", "Document hash (%s): %s", matchMethodName(KOREADER_STORE.getMatchMethod()),
              documentHash.c_str());
      return 1;
    case XP_KO_HASH_ALTERNATE:
      alternateHash = calculateDocumentHashForMethod(epubPath, alternateMatchMethod(KOREADER_STORE.getMatchMethod()));
      return !alternateHash.empty() && alternateHash != documentHash;
    case XP_KO_FETCH_PRIMARY: {
      if (!KOREADER_STORE.getSyncClippings()) syncEngine::syncExtensions(epubPath, documentHash);
      const auto result = KOReaderSyncClient::getProgress(documentHash, remoteProgress);
      LOG_DBG("KOSync", "Primary remote (%s): result=%d http=%d doc=%s local=%.6f remote=%.6f xpath=%s",
              matchMethodName(KOREADER_STORE.getMatchMethod()), result, KOReaderSyncClient::lastHttpCode,
              documentHash.c_str(), localProgress.percentage, remoteProgress.percentage,
              remoteProgress.progress.c_str());
      return result;
    }
    case XP_KO_FETCH_ALTERNATE: {
      const auto result = KOReaderSyncClient::getProgress(alternateHash, scratch);
      LOG_DBG("KOSync", "Alternate remote (%s): result=%d http=%d doc=%s local=%.6f remote=%.6f xpath=%s",
              matchMethodName(alternateMatchMethod(KOREADER_STORE.getMatchMethod())), result,
              KOReaderSyncClient::lastHttpCode, alternateHash.c_str(), localProgress.percentage, scratch.percentage,
              scratch.progress.c_str());
      std::string{}.swap(alternateHash);
      return result;
    }
    case XP_KO_ADOPT_ALTERNATE:
      remoteProgress = std::move(scratch);
      return 0;
    case XP_KO_LOAD_BOOK:
      ensureEpubLoaded();
      return epub != nullptr;
    case XP_KO_CLIP_SYNC: {
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
      RenderLock lock;
      GfxRenderer::FrameBufferLoan loan(renderer);
#endif
      return syncEngine::syncExtensions(epubPath, documentHash);
    }
    case XP_KO_RELEASE_BOOK:
      releaseEpub();
      return 0;
    case XP_KO_UPLOAD_SEND: {
      WifiPowerSaveGuard psGuard;
      return KOReaderSyncClient::updateProgress(scratch);
    }
    case XP_KO_RADIO_STOP:
      esp_wifi_stop();
      return 0;
    case XP_KO_DIAGNOSTIC:
      switch (static_cast<XpKoDiagnostic>(a)) {
        case XP_KO_DIAG_SMART_MISSING:
          LOG_DBG("KOSync", "Smart sync: no remote progress found for known document hashes; uploading local %.6f",
                  localProgress.percentage);
          break;
        case XP_KO_DIAG_SMART_DECISION:
          LOG_DBG("KOSync", "Smart decision: doc=%s result=%d local=%.6f remote=%.6f remoteXpath=%s mapped=%d/%d",
                  documentHash.c_str(), static_cast<int>(b), localProgress.percentage, remoteProgress.percentage,
                  remoteProgress.progress.c_str(), remotePosition.spineIndex, remotePosition.pageNumber);
          break;
        case XP_KO_DIAG_SMART_UNKNOWN:
          LOG_DBG("KOSync", "Smart sync comparison unknown; opening manual selection");
          break;
      }
      return 0;
    case XP_KO_AUTH_REQUEST:
      return 0;
  }
  return 0;
}
void KOReaderSyncActivity::snapshotResources() {
  // Result alone borrows the book. Upload publishes Uploading and waits for
  // rendering before release; loading precedes Result and teardown holds RenderLock.
  if (painting.phase == XP_KO_RESULT) paintingEpub = epub.get();
}
void KOReaderSyncActivity::prepareText() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const auto* book = painting.phase == XP_KO_RESULT ? paintingEpub : nullptr;
  presentedSpine = book ? remotePosition.spineIndex : -1;
#else
  const auto* book = paintingEpub;
  paintingEpub = nullptr;
#endif
  {
    std::string released;
    released.swap(remoteChapter);
  }
  if (painting.phase != XP_KO_RESULT || !book) return;
  const int toc = book->getTocIndexForSpineIndex(remotePosition.spineIndex);
  remoteChapter = toc >= 0 ? book->getTocItem(toc).title
                           : std::string(tr(STR_SECTION_PREFIX)) + std::to_string(remotePosition.spineIndex + 1);
  snprintf(localChapterFallback, sizeof(localChapterFallback), "%s%d", tr(STR_SECTION_PREFIX),
           localPosition.spineIndex + 1);
  snprintf(remoteValue, sizeof(remoteValue), tr(STR_PAGE_OVERALL_FORMAT), remotePosition.pageNumber + 1,
           remoteProgress.percentage * 100);
  snprintf(localValue, sizeof(localValue), tr(STR_PAGE_TOTAL_OVERALL_FORMAT), localPosition.pageNumber + 1,
           localPosition.totalPages, localProgress.percentage * 100);
  deviceValue[0] = '\0';
  if (!remoteProgress.device.empty())
    snprintf(deviceValue, sizeof(deviceValue), tr(STR_DEVICE_FROM_FORMAT), remoteProgress.device.c_str());
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool KOReaderSyncActivity::restoreChapterLabel() {
  if (presentedSpine < 0) return true;
  // Release waits for the Uploading draw. This Result loan holds its render lock.
  Epub* book;
  {
    ModelLock lock(*this);
    book = epub.get();
  }
  if (!book) return false;
  const int toc = book->getTocIndexForSpineIndex(presentedSpine);
  remoteChapter =
      toc >= 0 ? book->getTocItem(toc).title : std::string(tr(STR_SECTION_PREFIX)) + std::to_string(presentedSpine + 1);
  return true;
}
#endif
const char* KOReaderSyncActivity::resourceText(uint32_t handle) const {
  switch (handle) {
    case 4:
      return remoteChapter.c_str();
    case 5:
      return remoteValue;
    case 6:
      return deviceValue;
    case 7:
      return localChapterName.empty() ? localChapterFallback : localChapterName.c_str();
    case 8:
      return localValue;
    default:
      return KOReaderUiActivity::resourceText(handle);
  }
}

void KOReaderSyncActivity::render(RenderLock&& lock) {
  KOReaderUiActivity::render(std::move(lock));
  // Scene text is borrowed only through the synchronous paint passes.
  std::string().swap(remoteChapter);
}
