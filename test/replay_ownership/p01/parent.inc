// Frozen startup release and portrait replay from 9d3ca90b6.
bool BootSplashPresentation::replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* detached,
                                    bool) {
  auto& renderer = *static_cast<GfxRenderer*>(owner);
  DetachedRows rows;
  const auto orientation = renderer.getOrientation();
  renderer.setOrientation(GfxRenderer::Portrait);
  const bool ready = prepareRows(renderer, rows);
  renderer.setOrientation(orientation);
  if (ready) PresentationSource::deliver(rows, use, context, detached);
  return ready;
}

void finishBoot(SimpleBands* owner) {
  if (owner->headerId == XP_UI_BOOT_HEADER) {
    auto* startup = static_cast<StartupBands*>(owner);
    const auto source = startup->next.receipt.source;
    if (startup->slot) {
      new (startup->slot) CrashRecord(startup->next);
      renderer.publishPresentation(&startup->slot->receipt.source);
    }
    LOG_INF("FBF", "%s bands=%u", startup->slot ? "Crash" : "Boot", startup->frame.bands());
    delete startup;
    if (source.owner == &renderer) renderer.publishPresentation(source.owner, source.replay);
    return;
  }
}
