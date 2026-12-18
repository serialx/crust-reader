#pragma once

#include <memory>
#include <string>
#include <utility>

#include "EndOfBookOptions.h"
#include "ReaderSession.h"
#include "activities/RustActivityAdapter.h"

class ReaderActivity : public RustActivityAdapter {
  friend class ActivityManager;  // turns pages for a Bluetooth remote (ActivityManager::remoteTurn)

 protected:
  XpUiReaderBaseModel baseModel{};
  std::string bookPath;
  std::unique_ptr<EndOfBookOptions> endOfBookOptions;
  // Borrowed only by the render task, from render() entry through publication.
  XpUiReaderBaseModel* renderFrame = nullptr;
  uint8_t runBase(uint8_t operation, uint8_t a = 0, uint8_t b = 0);
  uint32_t readBaseField(uint8_t field) const;
  void writeBaseField(uint8_t field, uint32_t value, bool fromRender = false);
  ReaderSession snapshotReaderSession() const;
  void resetReaderSession();
  void completeReaderSession();
  void queueForcedRefresh();
  void setRefreshCounter(int32_t value);
  int32_t& renderRefreshCounter();
  bool takeForcedRefresh();
  void markPageRendered();
  void rememberBookOnceRendered();

  explicit ReaderActivity(const char* name, GfxRenderer& renderer, MappedInputManager& mappedInput,
                          std::string bookPath, bool allowFastInitialRefresh);

  virtual bool loadBook() = 0;
  // Called when loadBook() failed. Return true to keep the activity alive
  // (e.g. showing a dialog); false finishes it (the default).
  virtual bool handleLoadFailure() { return false; }
  virtual std::string getBookTitle() const = 0;
  virtual std::string getBookAuthor() const { return ""; }
  virtual std::string getBookThumbBmpPath() const { return ""; }
  // Whole-book progress for the reader.exit plugin event, reusing the
  // per-reader ScreenshotInfo implementations.
  //
  // Upstream added this helper in d3e55c53 with an earlier slice of this
  // feature, then removed it in c1e1fec3 as dead code once no caller remained
  // ("removes unnecessary wrapper structs"). It is reinstated here because this
  // change reintroduces the callers: ReaderActivity.cpp uses it for the progress
  // string and for the session's render-complete basis points.
  int getProgressPercent() const { return getScreenshotInfo().progressPercent; }
  virtual int getProgressBasisPoints() const { return getProgressPercent() * 100; }

  virtual bool chapterMenu(XpXtcMenuPhase phase, XpXtcMenu& menu) = 0;
  virtual bool pageTurn(bool isForward) = 0;
  virtual bool skipPages(int amount) { return pageTurn(amount > 0); }
  virtual bool isAtEndOfBook() const = 0;
  virtual void onReturnFromEndOfBook() {}

  virtual bool renderBook(XpXtcPaint& paint) = 0;
  virtual void applyInitialOrientation();
  virtual void onEndOfBookRendered() {}

  void backInput(int32_t action, void* data);
  static void progress(int32_t phase, int32_t status, XpXtcProgress& frame);
  /** True while the end-of-book suggestion menu is on screen and owning input. */
  bool endOfBookMenuActive() const;
  /** True while a toolbar, panel or menu over the page owns the device keys: a remote turn is refused. */
  virtual bool inputOverPage() const { return endOfBookMenuActive(); }
  bool handleEndOfBookMenu(bool suppressConfirmRelease = false);
  bool handleEndOfBookPageTurn(bool prevTriggered, bool nextTriggered);
  void clearEndOfBookOptionsIfNeeded();
  void disableFastInitialRefresh();
  void notePageTurn(bool forward, bool succeeded);
  void flushReaderSession();

 public:
  ~ReaderActivity() override = default;

  static std::unique_ptr<ReaderActivity> create(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                                std::string path, bool allowFastInitialRefresh);

  void onEnter() override;
  void onExit() override;
  void prepareForSleep() override;
  void loop() override;
  void render(RenderLock&& lock) override;

  bool isReaderActivity() const final { return true; }
  ReaderActivity* readerControls() final { return this; }
  bool acceptsRemoteInput() const final;
  bool handleForcedRefresh() final;
};
