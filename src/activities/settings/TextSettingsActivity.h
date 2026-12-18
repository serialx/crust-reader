#pragma once
#include <xp_ui_text_settings.h>

#include <string>
#include <vector>

#include "ReaderFontSizes.h"
#include "TextSettingsPreview.h"
#include "activities/RustActivityAdapter.h"
#include "activities/reader/ReaderChromeListActivity.h"
#include "components/OptionPopup.h"

class TextSettingsActivity final : public RustActivityAdapter {
 public:
  enum class Tab : uint8_t { Family, Size, Layout, Style, Count };
  TextSettingsActivity(GfxRenderer&, MappedInputManager&, const ReaderFontCatalog*, Tab initialTab = Tab::Family);
  void onEnter() override;
  void onExit() override;
  void loop() override;
  void render(RenderLock&&) override;

 private:
  struct FontEntry {
    std::string name;
    bool isBuiltin;
    uint8_t settingIndex;
  };
  struct SizeEntry {
    std::string name;
    uint8_t pointSize;
  };
  const ReaderFontCatalog* registry_;
  OptionPopup optionPopup_;
  std::vector<FontEntry> fonts_;
  std::vector<SizeEntry> sizes_;
  textsettings::PreviewLayout previewLayout_;
  XpUiTextState state{}, rendering{}, next{};
#if CROSSPOINT_VECTOR_FONTS
  uint8_t publisher = 0;
#endif
  XpUiTextValues values{};
  XpUiTextLayout layout{};
  XpUiReaderHitLayout publishedHits{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  // Once published, the next hit map is free until the following render.
  union {
    XpUiReaderHitLayout nextHits{};
    ListBandPresentation::Receipt receipt;
  };
#else
  XpUiReaderHitLayout nextHits{};
#endif
  ReaderChromeCommands commands;
  Publication publication{};
  char rowValues[7][16]{};
  const char* rowText[7]{};
  char caption[128]{};
  int32_t renderingScroll = 0;
  bool touchActivated = false;
  void rustSceneFailed() override { touchActivated = false; }
  int rebuildSizeList();
  bool applyFamily(int index);
  bool applySize(int index);
  void activateRow(int index);
  const char* text(uint32_t handle) const;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  bool tryTextBands(const XpUiScene&);
  static const char* bandLabel(void*, uint32_t);
  static bool replayText(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  void renderTextBands();
#endif
  XpUiReaderRows rows();
  Publication* rustPublication() override { return &publication; }
  bool buildRustScene(XpUiScene&) override;
  bool rustSceneCurrent() const override;
  void rustPublished() override;
  XpUiPaint rustResources() override;
  XpUiInterest rustInterest(uint32_t now) const override { return xp_ui_text_interest(&state, now); }
  XpUiEffect updateRust(const XpUiInput&) override;
  void applyRustEffect(const XpUiEffect&) override;
};
