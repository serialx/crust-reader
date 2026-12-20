#include "CatalogActivity.h"

#include <Arduino.h>
#include <FontCacheManager.h>
#include <FreeInkUIIcon.h>
#include <Logging.h>
#include <Memory.h>
#include <WiFi.h>

#include "MappedInputManager.h"
#include "SilentRestart.h"
#include "activities/network/WifiSelectionActivity.h"
#include "activities/util/KeyboardEntryActivity.h"
#include "components/UiAppHelpers.h"
#include "components/icons/search32.h"

using catalog::Command;
using catalog::Event;

static_assert(HttpDownloader::OK == 0 && HttpDownloader::HTTP_ERROR == 1 && HttpDownloader::ABORTED == 3 &&
              HttpDownloader::UNAUTHORIZED == 4 && HttpDownloader::REQUEST_TOO_LARGE == 5);
static_assert(HttpDownloader::MIN_TLS_FREE_HEAP == 40000 && HttpDownloader::MIN_TLS_MAX_ALLOC == 20000);
static_assert(static_cast<int>(CatalogActivity::State::AUTH) == XP_UI_CATALOG_AUTH);

void CatalogActivity::onExit() {
  CatalogUiActivity::onExit();
  if (catalog::next(Event::Exit, WiFi.getMode() != WIFI_MODE_NULL) == Command::DisconnectAndRestart) {
    WiFi.disconnect(false);
    delay(30);
    silentRestart();
  }
}

void CatalogActivity::fail(const StrId message, const std::string& detail) {
  ResourceLock resourceLock(*this);
  setState(State::ERROR);
  errorMessage = I18N.get(message);
  if (!detail.empty()) errorMessage += " (" + detail + ")";
  requestUpdate();
}

void CatalogActivity::beginLoading() {
  ResourceLock resourceLock(*this);
  setState(State::LOADING);
  statusMessage = tr(STR_LOADING);
  requestUpdate(true);
}

void CatalogActivity::checkAndConnectWifi(bool retry) {
  auto command = catalog::next(Event::WifiStatus, WiFi.status() == WL_CONNECTED);
  if (command == Command::CheckAddress)
    command = catalog::next(Event::Address, WiFi.localIP() != IPAddress(0, 0, 0, 0), retry);
  if (command == Command::PickWifi)
    launchWifiSelection();
  else if (command == Command::Retry)
    retryBrowse();
  else
    startBrowse();
}

Command CatalogActivity::transition(Event event, bool value) {
  ResourceLock resources(*this);
  ModelLock lock(*this);
  return catalog::next(event, value, 0, &ui);
}

void CatalogActivity::launchWifiSelection() {
  auto wifi = makeUniqueNoThrow<WifiSelectionActivity>(renderer, mappedInput);
  if (transition(Event::WifiAllocated, wifi != nullptr) != Command::Push) {
    LOG_ERR("CAT", "OOM: Wi-Fi selection");
    fail(StrId::STR_MEMORY_ERROR);
    return;
  }
  requestUpdate();
  startActivityForResult(std::move(wifi), [this](const ActivityResult& result) {
    if (catalog::next(Event::WifiResult, result.isCancelled) == Command::WifiCancelled)
      wifiSelectionCancelled();
    else
      startBrowse();
  });
}

void CatalogActivity::wifiSelectionCancelled() { fail(StrId::STR_WIFI_CONN_FAILED); }

void CatalogActivity::launchSearch() {
  auto keyboard = makeUniqueNoThrow<KeyboardEntryActivity>(renderer, mappedInput, tr(STR_SEARCH), searchPrefill());
  if (transition(Event::KeyboardAllocated, keyboard != nullptr) != Command::Push) {
    LOG_ERR("CAT", "OOM: search keyboard");
    fail(StrId::STR_MEMORY_ERROR);
    return;
  }
  requestUpdate();
  startActivityForResult(std::move(keyboard), [this](const ActivityResult& result) {
    if (transition(Event::SearchResult, result.isCancelled) == Command::Search)
      performSearch(std::get<KeyboardResult>(result.data).text);
    else
      requestUpdate();
  });
}

void CatalogActivity::catalogEffect(const XpUiEffect& effect) {
  switch (static_cast<catalog::Input>(effect.reserved[1])) {
    case catalog::Input::Search:
      launchSearch();
      break;
    case catalog::Input::Retry:
      checkAndConnectWifi(true);
      break;
    case catalog::Input::Cancel:
      cancelDownload = true;
      break;
    case catalog::Input::Ignore:
      break;
  }
}
const char* CatalogActivity::catalogText(uint32_t handle) const {
  switch (handle) {
    case 0x80000003:
      return statusMessage.c_str();
    case 0x80000006:
      return errorMessage.c_str();
    case 0x80000009:
      if (paintState.progress >= 1024 * 1024)
        snprintf(bytesText, sizeof(bytesText), "%u.%u MB", unsigned(paintState.progress >> 20),
                 unsigned((paintState.progress >> 10) % 1024 * 10 / 1024));
      else
        snprintf(bytesText, sizeof(bytesText), "%u KB", unsigned(paintState.progress >> 10));
      return bytesText;
    default:
      return CatalogUiActivity::catalogText(handle);
  }
}

void CatalogActivity::beginDownload(const std::string& title) {
  ResourceLock resourceLock(*this);
  const auto command = transition(Event::BeginDownload);
  statusMessage = title;
  downloadProgress = downloadTotal = 0;
  cancelDownload = goHomeAfterCancel = false;
  if (command == Command::Redraw) requestUpdate(true);
}

void CatalogActivity::onDownloadProgress(const size_t downloaded, const size_t total) {
  // Home cancels immediately; other configured actions are deferred to the
  // next main-loop pass by the transfer input pump.
  mappedInput.update(true);
  const bool back = mappedInput.wasReleased(MappedInputManager::Button::Back);
  const auto command = catalog::next(Event::Pump, back, mappedInput.wasHomeGesture());
  if (command == Command::CancelForHome) goHomeAfterCancel = true;
  if (command == Command::Cancel || command == Command::CancelForHome) cancelDownload = true;
  const auto touch = touchSnapshotFrom(mappedInput);
  if (touch.touchReleased) {
    // Reuse the Rust adapter's published hit routing during the transfer pump.
    RustActivityAdapter::loop();
  }
  const auto now = millis();
  bool redraw;
  {
    ModelLock lock(*this);
    downloadProgress = downloaded;
    downloadTotal = total;
    redraw = catalog::next(Event::Progress, downloaded, total, &ui, now) == Command::Redraw;
  }
  if (redraw) requestUpdate(true);
}

HttpDownloader::DownloadError CatalogActivity::downloadFile(const std::string& url, const std::string& dest,
                                                            const std::string& user, const std::string& password,
                                                            const std::vector<HttpDownloader::Header>& headers,
                                                            const std::string* postBody, const char* postContentType,
                                                            std::string* disposition) {
  downloadProgress = downloadTotal = 0;
  Command command;
  {
    ModelLock lock(*this);
    command = catalog::next(Event::Prepare, 0, 0, &ui);
  }
  // Rebuildable SD-font caches can hold tens of KB the TLS session needs for
  // a multi-MB file; release them up front (they repopulate on demand) and
  // refuse to start below the floor. A doomed transfer otherwise dies
  // mid-stream with MEMORY_E, or abort()s on an interior allocation.
  if (command == Command::ReleaseCaches) {
    RenderLock lock;
    if (auto* fcm = renderer.getFontCacheManager()) fcm->releaseSdFontCaches();
  }
  lastDownloadStatus = 0;
  command = catalog::next(Event::FreeHeap, ESP.getFreeHeap());
  if (command == Command::CheckBlock)
    command = catalog::next(Event::LargestBlock, ESP.getMaxAllocHeap(), postBody != nullptr);
  if (command == Command::None) {
    LOG_ERR("CAT", "Low heap for download (%u free, %u max block)", ESP.getFreeHeap(), ESP.getMaxAllocHeap());
    return HttpDownloader::HTTP_ERROR;
  }
  if (command == Command::Post) {
    return HttpDownloader::postToFile(
        url, *postBody, postContentType ? postContentType : "application/octet-stream", dest,
        [this](size_t downloaded, size_t total) { onDownloadProgress(downloaded, total); }, &cancelDownload);
  }
  const auto result = HttpDownloader::downloadToFile(
      url, dest, [this](size_t downloaded, size_t total) { onDownloadProgress(downloaded, total); }, &cancelDownload,
      user, password, headers, false, disposition);
  if (catalog::next(Event::GetResult, result) == Command::ReadStatus) lastDownloadStatus = HttpDownloader::lastStatus();
  return result;
}

void CatalogActivity::finishDownload(const HttpDownloader::DownloadError result, const std::string& detail) {
  const auto command = catalog::next(Event::Finish, result, goHomeAfterCancel);
  if (command == Command::Home) {
    onGoHome();
  } else if (command == Command::Complete || command == Command::Cancelled) {
    downloadFinished(command == Command::Cancelled);
  } else {
    LOG_ERR("CAT", "Download failed: %d", static_cast<int>(result));
    fail(command == Command::RequestTooLarge ? StrId::STR_FETCH_FEED_FAILED : StrId::STR_DOWNLOAD_FAILED, detail);
  }
}
