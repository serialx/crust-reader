#include "ReaderSync.h"

#include <GfxRenderer.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <Memory.h>
#include <esp_wifi.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "ReaderUtils.h"
#include "SilentRestart.h"
#include "SyncBridge.h"
#include "components/KOReaderBands.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "network/HttpTransfer.h"
#include "sync/SyncEngine.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

extern "C" const XpClippingTransport* xp_reader_clipping_open(void*, const void*);
extern "C" void xp_reader_clipping_close(void*);
struct readerSync::Records {
  std::string path, primary, alternate;
  KOReaderProgress remote{}, scratch{};
};
using readerSync::Labels;
using readerSync::Physical;
using readerSync::Records;
using readerSync::Replay;
using readerSync::Use;
namespace {
std::string copy(XpSyncSpan s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
XpKoRecord record(const KOReaderProgress& value) {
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
}
}  // namespace
extern "C" void xp_reader_sync_extensions(const Records& io) {
  syncEngine::syncProgressExtensions(io.path, io.primary);
}
enum class SyncRequestKind : uint8_t { Fetch, Upload, Authenticate, SignUp };
extern "C" uint32_t xp_reader_sync_request(Records* records, SyncRequestKind method, bool alternate) {
  switch (method) {
    case SyncRequestKind::Authenticate:
      return KOReaderSyncClient::authenticate();
    case SyncRequestKind::SignUp:
      return KOReaderSyncClient::createUser();
    case SyncRequestKind::Upload:
      return KOReaderSyncClient::updateProgress(records->scratch);
    case SyncRequestKind::Fetch:
      break;
  }
  auto& io = *records;
  if (!alternate) return KOReaderSyncClient::getProgress(io.primary, io.remote);
  const auto result = KOReaderSyncClient::getProgress(io.alternate, io.scratch);
  std::string{}.swap(io.alternate);
  return result;
}
extern "C" void xp_reader_sync_sidecar(Records& io) {
  Storage.readFileToString("KOSync", io.path + ".meta.json", 2 * 1024, io.scratch.metadata->extraJson);
}
const Physical XP_READER_SYNC = {
    .create =
        [](XpSyncSpan path) {
          auto io = makeUniqueNoThrow<Records>();
          if (io) io->path = copy(path);
          return io.release();
        },
    .destroy = [](Records* io) { delete io; },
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
    .hash =
        [](Records& io, bool alternate, XpSyncSpan hash) {
          auto& target = alternate ? io.alternate : io.primary;
          target = copy(hash);
          return !target.empty() && (!alternate || target != io.primary);
        },
    .clipOpen = [](void* slot, const Records& io) { return xp_reader_clipping_open(slot, &io.primary); },
    .clipClose = xp_reader_clipping_close,
#if CONFIG_IDF_TARGET_ESP32C3
    .loanFrame = true,
#else
    .loanFrame = false,
#endif
    .read =
        [](const Records& io, bool alternate, XpKoRecords& out) {
          out.primary = record(io.remote);
          if (alternate) out.alternate = record(io.scratch);
        },
    .adopt = [](Records& io) { io.remote = std::move(io.scratch); },
    .release = [](Records& io) { [[maybe_unused]] KOReaderProgress released = std::move(io.scratch); },
    .write =
        [](Records& io, XpSyncSpan path, float pct, const XpSyncRich* rich) {
          io.scratch = {};
          io.scratch.document = io.primary;
          io.scratch.progress = copy(path);
          io.scratch.percentage = pct;
          if (!rich) return;
          auto& position = io.scratch.position.emplace();
          position.pctQ = rich->pct;
          position.spineIndex = rich->spine;
          position.pageNumber = rich->page;
          position.totalPages = rich->pages;
          if (rich->has_paragraph) position.paragraphIndex = rich->paragraph;
          position.xpath = io.scratch.progress;
        },
    .metadata =
        [](Records& io, XpSyncSpan filename, XpSyncSpan title, XpSyncSpan author) {
          auto& m = io.scratch.metadata.emplace();
          m.filename = copy(filename);
          m.title = copy(title);
          m.authors = copy(author);
        },
    .extended =
        [](Records& io, const XpKoMetadata* fields) {
          if (!fields) return;
          auto& meta = *io.scratch.metadata;
          meta.isbn = copy(fields->isbn);
          meta.asin = copy(fields->asin);
          meta.series = copy(fields->series);
          if (fields->has_index) meta.seriesIndex = fields->index;
        },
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
        [](Labels& text, const Records& io, const char* const* formats, const XpSyncPosition& local,
           const XpSyncPosition& remote, float pct) {
          snprintf(text.fallback, sizeof(text.fallback), "%s%d", formats[0], local.spine + 1);
          snprintf(text.remote, sizeof(text.remote), formats[1], remote.page + 1, io.remote.percentage * 100);
          snprintf(text.local, sizeof(text.local), formats[2], local.page + 1, local.pages, pct * 100);
          text.device[0] = 0;
          if (!io.remote.device.empty())
            snprintf(text.device, sizeof(text.device), formats[3], io.remote.device.c_str());
        },
    .icons = {icon_download_24_bits, icon_upload_24_bits},
    .forget =
        [](void* owner) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
          auto* source = renderer.presentationSource();
          if (source && source->owner == owner) renderer.forgetPresentation(source);
#endif
        },
    .bands = [](void* storage, void* owner, Replay replay, void* unused, Use use, void* context, void* rows,
                bool repeat, uint16_t capacity, bool settings) -> uint16_t {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      static_assert(sizeof(KOReaderBands) <= 10 * sizeof(void*) && alignof(KOReaderBands) <= alignof(void*));
      if (!display.usesBandPath()) return 0;
      const PresentationSource source{owner, replay};
      if (unused) {
        new (storage) KOReaderBands{source, capacity, settings, settings ? nullptr : unused};
        return capacity;
      }
      const auto* live = renderer.presentationSource();
      if (!live || live->owner != owner || live->replay != source.replay) return 0;
      const auto* receipt = reinterpret_cast<const ListBandPresentation::Receipt*>(live);
      if (receipt->commands > capacity) return 0;
      new (storage) KOReaderBands{
          source, capacity, settings, nullptr, receipt, use, context, static_cast<DetachedRows*>(rows), repeat};
      return receipt->commands;
#else
      return 0;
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

#ifdef CROSSPOINT_UI_ORACLE
void seedReaderSyncResult(void* raw) {
  auto& record = static_cast<Records*>(raw)->remote;
  record.percentage = 0.75f;
  record.device = "Oracle reader";
}
#endif
