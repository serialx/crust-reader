#include "ReaderSync.h"

#include <GfxRenderer.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <Memory.h>
#include <esp_wifi.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "ReaderUtils.h"
#include "SilentRestart.h"
#include "SyncBridge.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "network/HttpTransfer.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

using readerSync::Labels;
using readerSync::Physical;
// Keep the original request tags and ABI for account screens.
enum class SyncRequestKind : uint8_t { Authenticate = 2, SignUp = 3 };
extern "C" uint32_t xp_reader_sync_request(void*, SyncRequestKind method, bool) {
  switch (method) {
    case SyncRequestKind::Authenticate:
      return KOReaderSyncClient::authenticate();
    case SyncRequestKind::SignUp:
      return KOReaderSyncClient::createUser();
  }
  return KOReaderSyncClient::AUTH_FAILED;
}
const Physical XP_READER_SYNC = {
    .options =
        [](float pct) {
          return XpKoOptions{pct,
                             static_cast<uint8_t>(KOREADER_STORE.getSyncBehavior() == KOReaderSyncBehavior::SMART),
                             KOREADER_STORE.getSyncClippings(),
                             KOREADER_STORE.supportsRichProgress(),
                             KOREADER_STORE.getSendMetadata(),
                             KOREADER_STORE.supportsExtendedMetadata(),
                             0,
                             {0, 0}};
        },
    .filename = [] { return KOREADER_STORE.getMatchMethod() == DocumentMatchMethod::FILENAME; },
    .http = [] { return &httptransfer::leaves(); },
    .stop = [] { esp_wifi_stop(); },
#if CONFIG_IDF_TARGET_ESP32C3
    .loanFrame = true,
#else
    .loanFrame = false,
#endif
    .orient = [] { ReaderUtils::applyOrientation(renderer, SETTINGS.orientation); },
    .bodyFont = []() -> int { return uiScaleSpec().bodyFontId; },
    .layout =
        [](XpKoLayout* out, int body, bool sync) {
          if (out)
            sampleKoLayout(renderer, mappedInputManager, *out, body, sync);
          else
            refreshSharedUiThemeTokens(body);
        },
    .format =
        [](Labels& text, const char* device, float percentage, const char* const* formats, const XpSyncPosition& local,
           const XpSyncPosition& remote, float pct) {
          snprintf(text.fallback, sizeof(text.fallback), "%s%d", formats[0], local.spine + 1);
          snprintf(text.remote, sizeof(text.remote), formats[1], remote.page + 1, percentage * 100);
          snprintf(text.local, sizeof(text.local), formats[2], local.page + 1, local.pages, pct * 100);
          text.device[0] = 0;
          if (device) snprintf(text.device, sizeof(text.device), formats[3], device);
        },
    .icons = {icon_download_24_bits, icon_upload_24_bits},
    .forget =
        [](void* owner) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
          auto* source = renderer.presentationSource();
          if (source && source->owner == owner) renderer.forgetPresentation(source);
#endif
        },
    .bands =
        [] {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
          return display.usesBandPath();
#else
          return false;
#endif
        },
    .source = [](void* owner) -> const void* {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      const auto* source = renderer.presentationSource();
      if (source && source->owner == owner) return source;
#endif
      return nullptr;
    },
    .prepareHome = prepareSilentRestartToHome};
