#pragma once

#include <xp_ui.h>

#include "Activity.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "components/SleepListSource.h"
class ReaderChromeCommands;
struct XpPaintedList;
#endif

// ActivityManager still owns navigation, results, and the one render task.
// Derived facades own Rust state and any bounded scene arena for their visit.
class RustActivityAdapter : public Activity {
 public:
  RustActivityAdapter(const char* name, GfxRenderer& renderer, MappedInputManager& input);
  void loop() override;
  void render(RenderLock&&) override;

 protected:
  struct Publication {
    XpUiScene scene{};
    bool ready = false;
  };
  // Only snapshot/update/publication use this lock, never layout, painting or refresh.
  portMUX_TYPE modelMutex = portMUX_INITIALIZER_UNLOCKED;
  class ModelLock {
    portMUX_TYPE& mutex;

   public:
    explicit ModelLock(RustActivityAdapter& owner);
    ~ModelLock();
    ModelLock(const ModelLock&) = delete;
    ModelLock& operator=(const ModelLock&) = delete;
  };
  // Published hits remain immutable while the next scene is built.
  virtual Publication* rustPublication() { return nullptr; }
  virtual bool buildRustScene(XpUiScene&) { return false; }
  // POD-only snapshot compatibility check under ModelLock, before publication.
  // Obsolete frames request a repaint without rejecting the user's input.
  virtual bool rustSceneCurrent() const { return true; }
  virtual void rustPublished() {}
  // Called by rejectRustScene under ModelLock: fixed POD only.
  // Builders return failure without invoking this callback.
  // Applies to Settings/KOReaderSettings, KOReader, Update and Catalog overrides too.
  virtual void rustSceneFailed() {}
#if !FREEINK_BAND_ONLY
  bool drawProgressWindow(XpUiScene scene, const XpUiPaint& paint, XpUiRect region) const;
#endif
  virtual XpUiPaint rustResources() { return {}; }
  virtual XpUiInterest rustInterest(uint32_t nowMs) const { return {}; }
  virtual XpUiEffect updateRust(const XpUiInput&) { return {}; }
  virtual void applyRustEffect(const XpUiEffect&) {}
  // Failure differs from not-yet-painted. Custom renderers must report every
  // rejection; only a complete successful publication may clear it. Hooks run
  // under ModelLock and may touch only scalars/fixed POD, never owning resources.
  void rejectRustScene();
  // An action waiting for RenderLock, ResourceLock or TextLock after the input
  // gate must recheck rustSceneRejected() after that wait, before acting.
  bool rustSceneRejected() const;
#if FREEINK_UC8253_RESIDENT_ONLY
  bool rustSceneRetryQueued() const;
#endif
  // Call before custom input, including native long presses and queued contacts.
  // Consumes failed/held-over gestures, preserves the family's cancel policy,
  // and schedules retry without waiting for the render task.
  bool consumeRejectedInput();
  virtual void cancelRejectedInput(const XpUiInput& input);
  bool paintRustScene(const XpUiScene& scene, bool publish = true);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
 public:
  static bool replayFrame(GfxRenderer&, const XpUiBuffer&, const ListBandPresentation::Receipt&, const XpUiPaint&,
                          ListBandPresentation::Freeze, PresentationSource::Use, void*, DetachedRows*);
  static bool captureDialogUnderlay(const PresentationSource*, DetachedRows&);
  static bool preparePaintedList(ListBandPresentation&, const XpUiScene&, XpPaintedList&);

 protected:
  void renderRowList(ReaderChromeCommands& commands, ListBandPresentation::Receipt& receipt,
                     ListBandPresentation::Freeze freeze, PresentationSource::Replay replay,
                     bool (*build)(RustActivityAdapter&, XpUiScene&, RowCuts*));
  void forgetListPresentation();
  static bool replayRecordedList(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  bool tryBandList(const XpUiScene& scene, ListBandPresentation::Freeze freeze);
  void renderBandList(ListBandPresentation::Freeze freeze, ListBandPresentation::Receipt* receipt = nullptr,
                      PresentationSource::Replay replay = nullptr,
                      const std::unique_ptr<XpUiCommand[]>* commands = nullptr, const uint16_t* capacity = nullptr,
                      DescribeSleepLeaf describe = nullptr);
  using WindowScreen = ListBandPresentation::WindowScreen;
  bool tryBandList(const XpUiScene& scene, ListBandPresentation::Freeze freeze, ListBandPresentation::Receipt* receipt,
                   PresentationSource::Replay replay, WindowScreen screen = WindowScreen::None, RowCuts* cuts = nullptr,
                   XpChapterCuts* chapters = nullptr);
  bool replayList(const XpUiBuffer& buffer, const ListBandPresentation::Receipt& receipt,
                  ListBandPresentation::Freeze freeze, PresentationSource::Use use, void* context,
                  DetachedRows* serial);
#endif
  void finishPaintedScene(const XpUiScene& scene, bool publish);
  void publishRustScene(const XpUiScene& scene);
  XpUiInput sampleRustInput() const;
  // Borrow only under ModelLock, including a contact sampled outside the lock.
  XpUiSceneGate& sceneGate() { return gate; }

 private:
  XpUiSceneGate gate{};

 protected:
  XpUiMetrics rustMetrics() const;
};
