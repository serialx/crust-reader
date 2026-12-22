struct Receipt {
  PresentationSource source;
  int status;
  uint32_t digest;
  uint16_t commands;
  uint8_t rest[46];
};
ListBandPresentation(GfxRenderer&, const XpUiScene& view) : scene(view) {}
void replay(const Receipt& saved) { CHECK(scene.command_count == saved.commands && scene.refresh == XP_UI_NONE); }
void record(Receipt&) { CHECK(scene.refresh == XP_UI_FAST); }
XpUiPlan* recordingList() { return listPlan.get(); }
bool screenHeader(XpUiCommand, XpUiRect, const char*, const char*, bool) { return true; }
bool footer(XpUiCommand, XpUiRect, int) { return true; }
bool install() { return !rejectInstall; }
bool reproducesOriginal() { return !digestMismatch; }
static bool deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use visit, void* ctx,
                    DetachedRows* out) {
  if (out) {
    static constexpr DetachedRows::Operations ops{[](void* p, int, int) { return static_cast<const uint8_t*>(p); },
                                                  [](void* p) { delete[] static_cast<uint8_t*>(p); }};
    frame->strip()[0] = 42;
    out->adopt(frame->scratch.release(), ops);
  } else {
    PresentationRows rows{};
    visit(ctx, rows);
  }
  return true;
}
