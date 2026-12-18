#pragma once
#include <Xtc.h>

#include <memory>

#include "activities/RustActivityAdapter.h"

class XtcReaderChapterSelectionActivity final : public RustActivityAdapter {
  // One fallible allocation per visit. Chapter strings stay in the book.
  struct Arena {
    XpUiCommand commands[78];
    XpUiInteraction hits[2][32];
    const char* hints[4]{};
    XpUiListState nextState{};
  };
  static_assert(sizeof(Arena) <= 4096);
  std::shared_ptr<Xtc> xtc;
  uint16_t chapterCount = 0;
  std::unique_ptr<Arena> arena;
  XpUiListState state{};
  Publication publication;
  int32_t renderingScroll = 0;
  uint8_t buildHits = 0;

  const char* text(uint32_t handle) const;
  XpUiResources resources();
  Publication* rustPublication() override { return &publication; }
  void rustPublished() override;
  void rustSceneFailed() override { state.last_repeat = 0; }
  XpUiInterest rustInterest(uint32_t nowMs) const override { return xp_ui_list_interest(&state, nowMs); }
  XpUiPaint rustResources() override;
  bool buildRustScene(XpUiScene& scene) override;
  XpUiEffect updateRust(const XpUiInput& input) override;
  void applyRustEffect(const XpUiEffect& effect) override;

 public:
  explicit XtcReaderChapterSelectionActivity(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                             const std::shared_ptr<Xtc>& xtc, const XpUiListState& initial);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  void render(RenderLock&& lock) override;

 private:
  static bool freeze(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  static bool replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);

 public:
#endif
  void onEnter() override;
  void onExit() override;
};
