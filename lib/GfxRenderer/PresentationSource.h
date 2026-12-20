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

// The renderer owns an overlay or a navigation receipt until the next presentation.
class OwnedPresentation : public PresentationSource {
 public:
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
  void retain() { references.fetch_add(1, std::memory_order_relaxed); }
  void release() {
    if (references.fetch_sub(1, std::memory_order_acq_rel) == 1) delete this;
  }

 protected:
  OwnedPresentation() : PresentationSource{this, visit}, underlying(this) {}
  explicit OwnedPresentation(const PresentationSource* parent) : PresentationSource{this, visit} {
    replaceUnderlay(parent);
  }
  virtual ~OwnedPresentation() {
    if (pinned) pinned->release();
  }
  virtual bool rows(Use, void*, DetachedRows*, bool) = 0;

 private:
  const PresentationSource* underlying;
  OwnedPresentation* pinned = nullptr;
  std::atomic<unsigned> references{1};
  static bool visit(void* raw, Use use, void* context, DetachedRows* detached, bool repeat) {
    auto* self = static_cast<OwnedPresentation*>(raw);
    self->retain();
    const bool ok = self->rows(use, context, detached, repeat);
    self->release();
    return ok;
  }
};
