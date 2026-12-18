#pragma once

#include <Xtc.h>
#include <xp_ui_boot.h>

#include <memory>
#include <optional>
#include <string>

#include "ReaderActivity.h"

struct XtcPresentation;

class XtcReaderActivity : public ReaderActivity {
  std::shared_ptr<Xtc> xtc;
  XpUiXtcState state{};

  enum class StatusBarOverlayPosition { Bottom, Top };
  struct StatusBarInfo {
    int currentPage;
    int pageCount;
    std::string title;
  };

  bool renderPage(XpXtcPaint& paint);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
 protected:
  struct Retry {
    uint32_t committed = 0;
    std::optional<uint32_t> requested;
  };
  virtual Retry* retryState() { return nullptr; }
  virtual XtcPresentation* displayedPage() { return nullptr; }

 private:
  enum class PageRenderResult { Drawn, Memory, Unreadable };
  PageRenderResult renderResidentPage(XpXtcPaint& paint);
  bool retryPage();
  static bool replayPage(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  static bool replayBarePage(void*, PresentationSource::Use, void*, DetachedRows*, bool);
#endif
  void renderStatusBarOverlay(GfxRenderer& renderer, StatusBarOverlayPosition position) const;
  StatusBarInfo getStatusBarInfo() const;
  enum class BasePass { Mono, ResidentGray, BufferedGray };
  void displayBase(XpXtcPaint& paint, BasePass pass);
  void loadProgress();

  bool loadBook() override;
  std::string getBookTitle() const override { return xtc ? xtc->getTitle() : ""; }
  std::string getBookAuthor() const override { return xtc ? xtc->getAuthor() : ""; }
  std::string getBookThumbBmpPath() const override { return xtc ? xtc->getThumbBmpPath() : ""; }
  bool chapterMenu(XpXtcMenuPhase phase, XpXtcMenu& menu) override;
  bool renderBook(XpXtcPaint& paint) override;
  void applyInitialOrientation() override;

 public:
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  static std::unique_ptr<XtcReaderActivity> create(GfxRenderer&, MappedInputManager&, std::string, bool);
#endif
  explicit XtcReaderActivity(GfxRenderer& renderer, MappedInputManager& mappedInput, std::string bookPath,
                             bool allowFastInitialRefresh)
      : ReaderActivity("XtcReader", renderer, mappedInput, std::move(bookPath), allowFastInitialRefresh) {}
  ~XtcReaderActivity() override = default;

  bool pageTurn(bool isForward) override;
  bool skipPages(int amount) override;
  bool isAtEndOfBook() const override;
  void onReturnFromEndOfBook() override;

  ScreenshotInfo getScreenshotInfo() const override;
};
