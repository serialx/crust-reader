#pragma once

#include <xp_display.h>

#include <atomic>
#include <cstdint>
#include <cstring>
#include <utility>

#include "ResidentPanelGeometry.h"

struct Rect;
class GfxRenderer;
class OptionPopup;
struct PopupRequest {
  const char* message;  // A progress update refers to the current message.
  const Rect& bounds;
  int progress;
  void (*refresh)(const GfxRenderer&);
  const OptionPopup* options = nullptr;
};

// Both handles are borrowed under the render lock.
struct PresentationRows {
  void* owner;
  bool (*paint)(void*, uint8_t*, int, int);
  bool (*popup)(void*, const PopupRequest&) = nullptr;
  uint8_t* redrawScratch = nullptr;
  bool paintRows(uint8_t* dest, int first, int rows) const { return paint(owner, dest, first, rows); }
};

// What the Rust popup layer (app/scene/overlay.rs) asks of a native list, see xp_native_list_frame.
enum class XpListFrame : uint32_t {
  Take,    // The visitor keeps the lent frame. Every source but a live native list refuses this.
  Popup,   // Record and send one popup above a taken frame.
  Lend,    // Lend the rows of a taken frame with its popups.
  Finish,  // Add the popups to detached rows that a list gave without them.
};

// Frozen commands and masks can outlive the render lock and their activity.
struct DetachedRows {
  struct Operations {
    const uint8_t* (*band)(void*, int first, int count);
    void (*release)(void*);
    bool (*prepare)(void*) = nullptr;
    void (*releasePixels)(void*) = nullptr;
    // Exclusive writable strip. The next band() call must rebuild every byte.
    uint8_t* (*redrawScratch)(void*) = nullptr;
#if FREEINK_DEVICE_X3
    size_t (*planBytes)(void*) = nullptr;
#endif
    // After prepare succeeds, every in-bounds native band remains available until releasePixels or reset.
    bool allBandsPrepared = false;
  };
  static constexpr int bandHeight = residentpanel::bandRows;
  DetachedRows() = default;
  DetachedRows(DetachedRows&& other) noexcept : owner(other.owner), operations(other.operations) {
    other.owner = nullptr;
    other.operations = nullptr;
  }
  void swap(DetachedRows& other) {
    std::swap(owner, other.owner);
    std::swap(operations, other.operations);
  }
  DetachedRows(const DetachedRows&) = delete;
  DetachedRows& operator=(const DetachedRows&) = delete;
  ~DetachedRows() { reset(); }
  void adopt(void* frame, const Operations& ops) {
    reset();
    owner = frame;
    operations = &ops;
  }
  explicit operator bool() const { return operations != nullptr; }
  // Transfer the captured loan to the Rust sleep owner without copying its strip.
  void take(void*& out, const Operations*& ops) {
    out = std::exchange(owner, nullptr);
    ops = std::exchange(operations, nullptr);
  }
  // Capture input for Quick Resume, whose saved image follows the current file.
  bool allowChangedSource = false;
  // Operation input. A sleep loan may own compact redraw operands until power-down.
  bool forSleep = false;
  // The popup layer adds the popups of a live list after the list route has returned.
  bool deferPopups = false;
  bool prepare() {
    if (!operations) return false;
    if (!operations->prepare || operations->prepare(owner)) return true;
    reset();
    return false;
  }
  uint8_t* redrawScratch() const {
    return operations && operations->redrawScratch ? operations->redrawScratch(owner) : nullptr;
  }
#if FREEINK_DEVICE_X3
  size_t planBytes() const { return operations && operations->planBytes ? operations->planBytes(owner) : 0; }
#endif
  bool allBandsPrepared() const { return operations && operations->allBandsPrepared; }
  bool canReleasePixels() const { return operations && operations->releasePixels; }
  bool releasePixels() {
    if (!operations || !operations->releasePixels) return false;
    operations->releasePixels(owner);
    return true;
  }
  const uint8_t* band(int first, int count) const { return operations->band(owner, first, count); }
  void reset() {
    if (operations) operations->release(owner);
    owner = nullptr;
    operations = nullptr;
  }

 private:
  void* owner = nullptr;
  const Operations* operations = nullptr;
};

struct PresentationSource {
  using Use = void (*)(void*, PresentationRows&);
  using Replay = bool (*)(void*, Use, void*, DetachedRows*, bool repeat);
  void* owner;
  Replay replay;
  static void deliver(DetachedRows& rows, Use use, void* context, DetachedRows* detached) {
    if (detached) {
      detached->swap(rows);
      return;
    }
    PresentationRows source{&rows, [](void* p, uint8_t* out, int first, int count) {
                              const auto* data = static_cast<const DetachedRows*>(p)->band(first, count);
                              if (!data) return false;
                              if (out != data) memcpy(out, data, count * residentpanel::stride());
                              return true;
                            }};
    source.redrawScratch = rows.redrawScratch();
    use(context, source);
  }
  bool captureDetachedRows(DetachedRows& out, bool repeat = false) const {
    return replay(owner, nullptr, nullptr, &out, repeat);
  }
  bool withPresentationRows(Use use, void* context) const { return replay(owner, use, context, nullptr, false); }
};

// A shown screen that can outlive its activity: a popup layer, or a screen kept while the next one opens.
// Whoever holds one has a counted reference. All of them share one replay function, so one comparison
// recognises them. The owner is C++ (a subclass) or Rust (app/scene/kept.rs has the same layout).
class OwnedPresentation : public PresentationSource {
 public:
  // One constant table per kind of owner.
  struct Operations {
    bool (*rows)(OwnedPresentation*, Use, void*, DetachedRows*, bool repeat);
    void (*destroy)(OwnedPresentation*);  // Runs once, after the last release.
  };
  const PresentationSource* root() const { return underlying; }
  bool isOverlay() const { return underlying != this; }
  void replaceUnderlay(const PresentationSource* source) {
    auto* next = from(source);
    if (next) next->retain();
    if (pinned) pinned->release();
    pinned = next;
    underlying = source;
  }
  static OwnedPresentation* from(const PresentationSource* source) {
    return source && source->replay == visit ? static_cast<OwnedPresentation*>(source->owner) : nullptr;
  }
  // The mark that a Rust owner stores as its replay function.
  static constexpr Replay mark() { return visit; }
  void retain() { references.fetch_add(1, std::memory_order_relaxed); }
  void release() {
    if (references.fetch_sub(1, std::memory_order_acq_rel) == 1) operations->destroy(this);
  }

 protected:
  explicit OwnedPresentation(const Operations& kind)
      : PresentationSource{this, visit}, operations(&kind), underlying(this) {}
  OwnedPresentation(const Operations& kind, const PresentationSource* parent)
      : PresentationSource{this, visit}, operations(&kind) {
    replaceUnderlay(parent);
  }
  ~OwnedPresentation() {
    if (pinned) pinned->release();
  }
  template <class Owner>
  static void destroy(OwnedPresentation* screen) {
    delete static_cast<Owner*>(screen);
  }
  const Operations* const operations;

 private:
  const PresentationSource* underlying;
  OwnedPresentation* pinned = nullptr;
  std::atomic<unsigned> references{1};
  static bool visit(void* raw, Use use, void* context, DetachedRows* detached, bool repeat) {
    auto* self = static_cast<OwnedPresentation*>(raw);
    self->retain();
    const bool ok = self->operations->rows(self, use, context, detached, repeat);
    self->release();
    return ok;
  }
};
static_assert(sizeof(OwnedPresentation) == 6 * sizeof(void*));
