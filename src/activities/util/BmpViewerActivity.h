#pragma once

#include <I18n.h>

#include <functional>
#include <string>

#include "MappedInputManager.h"
#include "activities/boot_sleep/BootUiActivity.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "components/ReaderActionPresentation.h"
#endif

struct ViewerUnderlay;

class BmpViewerActivity final : public BootUiActivity {
 public:
  BmpViewerActivity(GfxRenderer& renderer, MappedInputManager& mappedInput, std::string filePath);

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ~BmpViewerActivity() override;
  static std::unique_ptr<BmpViewerActivity> create(GfxRenderer&, MappedInputManager&, std::string);
#endif
  void onEnter() override;
  void onExit() override;
  void loop() override;
  void render(RenderLock&&) override {
    if (!rustSceneRejected()) return;
#if FREEINK_UC8253_RESIDENT_ONLY
    if (retryPendingDiagnostic()) return;
#endif
    paintImageView();
  }
  XpUiInterest rustInterest(uint32_t) const override;
  XpUiEffect updateRust(const XpUiInput&) override;
  void applyRustEffect(const XpUiEffect&) override;
  void drawBootHints() override;
  void drawImageHints(uint8_t flags);

 private:
  void loadSiblingImages();
  void doSetSleepCover();
  bool canSetSleepCover() const;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  bool drawViewerImage(ViewerUnderlay&, class Bitmap* parsed = nullptr);
  bool finishViewerImage(int progress, class Bitmap* parsed = nullptr);
#endif
#if FREEINK_UC8253_RESIDENT_ONLY
  bool retryPendingDiagnostic();
#endif
  void showImageError(StrId error, uint8_t flags = 0);
  bool renderImage();
  void paintImageView(ViewerUnderlay* outgoing = nullptr);
  void enterImage(ViewerUnderlay* outgoing);
  bool saveJpegSleepCover(bool& shortage);
  bool copySleepCover(const char* destination, bool& shortage);

  std::string filePath;
  std::vector<std::string> siblingImages;
  bool longPress = false;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct ViewerReceipt {
    ReaderActionLabels actions{};
    union {
      uint32_t generation = 0;
      StrId diagnostic;
    };
    int selected = -1;
    int retry = -1;
    bool retryCurrent = false;
    bool retryCover = false;
    bool coverLoading = false;
    uint8_t confirmedSelection = UINT8_MAX;
    StrId pendingError = StrId::_COUNT;
    uint8_t pendingErrorHints = 0;
  };

  ViewerReceipt* displayedImage() { return display.usesBandPath() ? &imageReceipt : nullptr; }
  friend struct ViewerUnderlay;
  static bool replayImage(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  static bool replayCover(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  static bool replayDiagnostic(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  static bool replayBareDiagnostic(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  static bool rememberActions(void*, const ReaderActionLabels&);
  static bool replayBareImage(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  bool committedImage = false;
  uint8_t committedHints = 0;
  bool presentImage(class ViewerImagePresentation&);
  void selectSibling(const std::string& directory, int index);
#endif
  XpUiImageState state{-1, 0, 0, {}};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ViewerReceipt imageReceipt;
#endif
};
