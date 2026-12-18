#include "SyncBridge.h"

extern "C" void xp_test_koreader_sync(const XpKoOptions*, const XpKoServices*, const XpKoProgress*,
                                      uint32_t (*)(void*, const XpKoProgress*, uint8_t), uint8_t (*)(void*));
extern "C" void xp_test_koreader_saved(const XpKoServices*, uint8_t);

static uint32_t mapFixture(void* context, const XpKoProgress* progress, uint8_t alternate) {
  auto& activity = *static_cast<KOReaderSyncActivity*>(context);
  {
    GfxRenderer::FrameBufferLoan loan(activity.renderer);
    XpKoRecords records{};
    progress->read(context, alternate, &records);
    assert(records.book == &live && live);
    const auto map = [&](const XpKoRecord& record) {
      SavedProgressPosition saved{{reinterpret_cast<const char*>(record.path.data), record.path.len},
                                  record.percentage};
      return ProgressMapper::toCrossPoint(activity.epub, saved, activity.renderer, records.local.spine,
                                          records.local.pages);
    };
    auto chosen = map(records.primary);
    bool adopt = false;
    if (alternate) {
      auto other = map(records.alternate);
      adopt = selectRemoteRecord(chosen, records.primary.percentage, other, records.alternate.percentage) ==
              RemoteRecordChoice::Alternate;
      if (adopt) chosen = other;
    }
    const auto position = syncPosition(chosen);
    progress->select(context, alternate, adopt, &position);
  }
  return static_cast<uint32_t>(compareProgress(activity.localPosition, activity.localProgress.percentage,
                                               activity.remotePosition, activity.remoteProgress.percentage));
}
static uint8_t saveFixture(void* context) {
  auto& activity = *static_cast<KOReaderSyncActivity*>(context);
  const auto& p = activity.remotePosition;
  return EpubReaderUtils::saveProgress(*activity.epub, p.spineIndex, p.pageNumber, 0,
                                       p.hasVisibleTextOffset ? std::optional(p.visibleTextOffset) : std::nullopt);
}
static uint8_t syncFixture(uint8_t event, uint8_t plugin, const XpKoOptions* options, const XpKoServices* services,
                           const XpKoProgress* progress) {
  if (event != XP_KO_RUN) {
    assert(!options && !progress);
    return xp_ui_koreader_sync(event, plugin, options, services, progress);
  }
  assert(options && progress);
  xp_test_koreader_sync(options, services, progress, mapFixture, saveFixture);
  return XP_KO_DONE;
}
static void saveChoice(const XpKoServices* services, XpSyncSpan cache, const XpSyncPosition* position) {
  assert(cache.len == 5 && live && position->page == 3 && position->offset == 77);
  xp_test_koreader_saved(services, saveFixture(services->context));
}
#define xp_ui_koreader_sync syncFixture
#define xp_ui_koreader_save saveChoice
