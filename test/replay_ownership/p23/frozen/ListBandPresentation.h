#pragma once

#include <GfxRenderer.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PresentationSource.h>
#include <xp_display.h>

#include <climits>
#include <memory>

// One picture of the image viewer: an image, a white page or a recorded scene, with up to two labels above it.
// Every other screen records its picture in Rust (app/scene/list).
class ListBandPresentation {
 public:
  using Paint = void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect);
  using Release = void (*)(void*);
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  using Raster = bool (*)(void*, const XpGlyphTarget&);

  // Popup in app/viewer/device/bands.rs, Entry in app/scene/overlay.rs.
  struct Popup {
    enum class Kind : uint8_t { Empty, Message };
    const char* message = nullptr;
    int16_t value = INT16_MIN;  // INT16_MIN draws no progress bar.
    Kind kind = Kind::Empty;
  };

  ListBandPresentation(GfxRenderer& renderer, const XpUiScene& scene);
  ~ListBandPresentation();
  ListBandPresentation(const ListBandPresentation&) = delete;
  ListBandPresentation& operator=(const ListBandPresentation&) = delete;

  // Resolve the text and the resources of the scene once. Every band replays the recorded operations.
  bool prepare(const XpUiPaint& source, Freeze freeze);
  // The frame owns `owner` from here, also after a refusal.
  bool prepareRaster(Raster paint, void* owner, Release release);
  bool prepareWhite();
  // Resolve the leaf under its scene clip while its owner is live.
  bool stamp(Paint paint, void* owner, const XpUiCommand& command, XpUiRect clip);
  bool text(const XpUiCommand& command, XpUiRect clip, const char* value);
  // The two labels of the caller. A completed popup is written back. Without them the frame refuses every popup.
  void replay(Popup* labels) { shown = labels; }
  static bool deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use use, void* context,
                      DetachedRows* serial);
  bool install();

 private:
  struct Frozen;
  struct DropPlan {
    void operator()(XpUiPlan* plan) const { xp_ui_plan_drop(plan); }
  };
  using OwnedPlan = std::unique_ptr<XpUiPlan, DropPlan>;

  bool collect(const XpUiPaint& source);
  bool recordList(Freeze freeze, void* owner);
  size_t planBytes() const;
  bool reservePopupPlans(unsigned length);
  bool capturePopup(const Popup& popup, unsigned index);
  bool restorePopups();
  bool submitPopup(const PopupRequest& request);
  static bool popup(void* owner, const PopupRequest& request);
  bool paintRows(uint8_t* dest, int first, int rows);
  bool releaseDetachedRows(DetachedRows& rows);
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t);

  GfxRenderer& renderer;
  XpUiScene scene;
  XpGlyphTarget target{};
  XpDisplaySource source{};
  XpUiPaint resources{};
  std::unique_ptr<uint8_t[]> scratch;
  Raster raster = nullptr;
  void* rasterOwner = nullptr;
  Release releaseRaster = nullptr;
  Popup* shown = nullptr;
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0;
  unsigned calls = 0;
  uint32_t fontGeneration = 0;
  uint16_t completedRows = 0;
  uint8_t planCapacity = 0;
  bool complete = false, installed = false, wireInverted = false;
  bool popupsDeferred = false;
};
#endif
