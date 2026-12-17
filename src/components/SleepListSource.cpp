#include "SleepListSource.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FreeInkUIGfxRenderer.h>
#include <Memory.h>
#include <esp_memory_utils.h>

#include <cstring>

#include "OptionPopup.h"
#include "RecordingUiTarget.h"

namespace {
namespace fui = freeink::ui;
using Receipt = ListBandPresentation::Receipt;

struct Leaf {
  SleepListLeaf value;
  std::unique_ptr<char[]> strings;

  bool ownLabels() {
    size_t size;
    switch (value.kind) {
      case SleepListLeaf::Kind::Bytes:
        size = value.bytes.size;
        break;
      case SleepListLeaf::Kind::Qr:
        size = value.qr.size;
        break;
      case SleepListLeaf::Kind::PreparedBytes:
        size = value.prepared.size;
        break;
      default:
        return ownStrings();
    }
    if (!value.labels[0]) return false;
    strings = makeUniqueNoThrow<char[]>(size + 1);
    if (!strings) return false;
    memcpy(strings.get(), value.labels[0], size);
    strings[size] = 0;
    value.labels[0] = strings.get();
    return true;
  }

  bool ownStrings() {
    size_t bytes = 0;
    for (auto* s : value.labels)
      if (s && !esp_ptr_in_drom(s)) bytes += strlen(s) + 1;
    if (!bytes) return true;
    strings = makeUniqueNoThrow<char[]>(bytes);
    if (!strings) return false;
    char* at = strings.get();
    for (auto& s : value.labels) {
      if (!s || esp_ptr_in_drom(s)) continue;
      const size_t n = strlen(s) + 1;
      memcpy(at, s, n);
      s = at;
      at += n;
    }
    return true;
  }
};

struct SleepList {
  GfxRenderer& renderer;
  Receipt receipt;
  GfxRenderer::Orientation orientation;
  std::unique_ptr<XpUiCommand[]> commands;
  std::unique_ptr<Leaf[]> leaves;
  unsigned count = 0;
  DetachedRows underlay;
  DetachedRows pixels;
  std::unique_ptr<SavedOptionDialog> readerDialog;
  int selection = 0;
  std::unique_ptr<SavedOptionDialog> dialogs[2];

  SleepList(GfxRenderer& r, const Receipt& history) : renderer(r), receipt(history), orientation(r.getOrientation()) {
    receipt.source = {};
  }

  static bool resource(const XpUiCommand& c) {
    return c.kind == XP_UI_TEXT_HANDLE || c.kind == XP_UI_BITMAP || c.kind == XP_UI_PAGE;
  }

  bool copy(const XpUiCommand* original, void* owner, DescribeSleepLeaf describe) {
    for (unsigned i = 0; i < std::size(receipt.popups); ++i) {
      auto& popup = receipt.popups[i];
      using Kind = ListBandPresentation::Popup::Kind;
      if (popup.kind == Kind::Options) {
        dialogs[i] = SavedOptionDialog::capture(*popup.options);
        if (!dialogs[i]) return false;
        popup.kind = Kind::SavedOptions;
        popup.saved = dialogs[i].get();
      } else if (popup.kind != Kind::Empty && popup.kind != Kind::Message)
        return false;
    }
    commands = makeUniqueNoThrow<XpUiCommand[]>(receipt.commands);
    if (!commands) return false;
    std::copy_n(original, receipt.commands, commands.get());
    for (size_t i = 0; i < receipt.commands; ++i) {
      if (commands[i].kind == XP_UI_TEXT || commands[i].kind == XP_UI_HINT_TEXT) return false;
      count += resource(commands[i]);
    }
    leaves = makeUniqueNoThrow<Leaf[]>(count);
    if (count && !leaves) return false;
    unsigned index = 0;
    for (size_t i = 0; i < receipt.commands; ++i) {
      auto& c = commands[i];
      if (!resource(c)) continue;
      auto& leaf = leaves[index];
      if (!describe(owner, c, leaf.value) || !leaf.ownLabels()) return false;
      c.resource = ++index;
    }
    return true;
  }

  static bool freeze(void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& self = *static_cast<SleepList*>(raw);
    if (!c.resource || c.resource > self.count) return false;
    const auto& leaf = self.leaves[c.resource - 1].value;
    return freezeListLeaf(self.renderer, frame, c, clip, leaf);
  }

  bool build() {
    const XpUiScene scene{commands.get(), nullptr, nullptr, 1, receipt.commands, 0, 0, XP_UI_NONE, 0};
    const XpUiPaint paint{this, nullptr, nullptr,
                          [](void* p, uint32_t h, uint32_t gen) -> uint8_t {
                            return gen == 1 && h > 0 && h <= static_cast<SleepList*>(p)->count;
                          },
                          nullptr};
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    if (!frame) return false;
    if (underlay) {
      if (!underlay.prepare()) return false;
      frame->useDetachedUnderlay(underlay);
    }
    // Decode detached file operands before binding the recorder. Release them once masks or plans own their pixels.
    struct Prepared {
      SleepList& list;
      ~Prepared() {
        for (unsigned i = 0; i < list.count; ++i) {
          auto& leaf = list.leaves[i].value;
          if (leaf.needsPreparation() && leaf.prepared.owner) {
            leaf.prepared.release(leaf.prepared.owner);
            leaf.prepared.owner = nullptr;
          }
        }
      }
    } prepared{*this};
    for (unsigned i = 0; i < receipt.commands; ++i) {
      const auto& command = commands[i];
      if (!resource(command)) continue;
      auto& leaf = leaves[command.resource - 1].value;
      if (leaf.needsPreparation()) {
        leaf.prepared.owner = leaf.prepared.acquire(renderer, command, leaf);
        if (!leaf.prepared.owner) return false;
      }
    }
    frame->replay(receipt, !underlay);
    UiPlanMetrics metrics(renderer.getFontMap().raw());
    return frame->prepare(paint, freeze, true) &&
           (!readerDialog || frame->prepareSavedReaderDialog(*readerDialog, selection)) &&
           frame->reproducesOriginal() && ListBandPresentation::deliver(std::move(frame), nullptr, nullptr, &pixels);
  }

  static bool prepare(void* raw) {
    auto& self = *static_cast<SleepList*>(raw);
    if (self.pixels) return true;
    const auto old = self.renderer.getOrientation();
    self.renderer.setOrientation(self.orientation);
    const bool ready = self.build();
    self.renderer.setOrientation(old);
    return ready;
  }
};
}  // namespace

bool freezeListLeaf(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                    const SleepListLeaf& leaf) {
  switch (leaf.kind) {
    case SleepListLeaf::Kind::Qr:
      return frame.qrModules(c.rect, clip, reinterpret_cast<const uint8_t*>(leaf.labels[0]), leaf.qr.size,
                             leaf.qr.modules);
    case SleepListLeaf::Kind::Bytes:
    case SleepListLeaf::Kind::PreparedBytes:
    case SleepListLeaf::Kind::Prepared:
    case SleepListLeaf::Kind::Custom:
      return leaf.custom && leaf.custom(renderer, frame, c, clip, leaf);
    case SleepListLeaf::Kind::Text:
      return frame.text(c, clip, leaf.labels[0]);
    case SleepListLeaf::Kind::Header:
      return frame.screenHeader(c, clip, leaf.labels[0], leaf.labels[1], leaf.back);
    case SleepListLeaf::Kind::Footer:
      return frame.footer(c, clip, {leaf.labels[0], leaf.labels[1], leaf.labels[2], leaf.labels[3]});
    case SleepListLeaf::Kind::Icon:
      clip = ListBandPresentation::inside(clip, c.rect);
      [[fallthrough]];
    case SleepListLeaf::Kind::SceneClippedIcon: {
      struct Icon {
        GfxRenderer& renderer;
        const fui::BitmapRef& bitmap;
      } icon{renderer, leaf.icon};
      return frame.stamp(
          [](void* raw, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
            auto& data = *static_cast<Icon*>(raw);
            auto& renderer = data.renderer;
            const auto prev = renderer.getClipRect();
            renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
            fui::GfxRendererTarget target(renderer);
            const auto r = c->rect;
            RecordingUiTarget recording(target, renderer);
            recording.bitmap({r.x, r.y, r.w, r.h}, data.bitmap, fui::BitmapMode::Contain,
                             fui::Paint::solid(c->paint == 1 ? fui::Color::White : fui::Color::Black),
                             fui::Rotation::None);
            renderer.setClipRect(prev[0], prev[1], prev[2], prev[3]);
          },
          &icon, c, clip);
    }
  }
  return false;
}

static bool captureListOperands(GfxRenderer& renderer, const XpUiCommand* commands, unsigned capacity,
                                const Receipt& receipt, void* owner, DescribeSleepLeaf describe, DetachedRows& out,
                                DetachedRows* underlay, const OptionPopup* dialog, int selection,
                                bool deferPixels = false) {
  if (!commands || !receipt.commands || receipt.commands > capacity) return false;
  auto list = makeUniqueNoThrow<SleepList>(renderer, receipt);
  if (!list) return false;
  if (underlay) list->underlay.swap(*underlay);
  if (dialog) {
    list->readerDialog = SavedOptionDialog::capture(*dialog);
    if (!list->readerDialog) return false;
    list->selection = selection;
  }
  if (!list->copy(commands, owner, describe) || (!deferPixels && !SleepList::prepare(list.get()))) return false;
  static constexpr DetachedRows::Operations ops{
      [](void* raw, int y, int rows) { return static_cast<SleepList*>(raw)->pixels.band(y, rows); },
      [](void* raw) { delete static_cast<SleepList*>(raw); },
      SleepList::prepare,
      [](void* raw) {
        auto& list = *static_cast<SleepList*>(raw);
        list.pixels.reset();
        if (list.underlay) list.underlay.releasePixels();
      },
      [](void* raw) { return static_cast<SleepList*>(raw)->pixels.redrawScratch(); },
      [](void* raw) { return static_cast<SleepList*>(raw)->pixels.planBytes(); }};
  static constexpr DetachedRows::Operations once{ops.band, ops.release,       nullptr,
                                                 nullptr,  ops.redrawScratch, ops.planBytes};
  const bool repeat = !list->underlay || list->underlay.canReleasePixels();
  out.adopt(list.release(), repeat ? ops : once);
  return true;
}

bool captureSleepList(GfxRenderer& renderer, const XpUiCommand* commands, unsigned capacity, const Receipt& receipt,
                      void* owner, DescribeSleepLeaf describe, DetachedRows& out, DetachedRows* underlay,
                      const OptionPopup* dialog, int selection) {
  return renderer.presentationSource() == &receipt.source &&
         captureListOperands(renderer, commands, capacity, receipt, owner, describe, out, underlay, dialog, selection);
}

bool captureNetworkSleepList(GfxRenderer& renderer, const XpUiScene& scene, const Receipt& receipt, void* owner,
                             DescribeSleepLeaf describe, DetachedRows& out) {
  // Network teardown frees the radio heap before sleep first asks for pixels.
  return renderer.presentationSource() == &receipt.source &&
         captureListOperands(renderer, scene.commands, scene.command_count, receipt, owner, describe, out, nullptr,
                             nullptr, 0, true);
}

bool captureSuspendedList(GfxRenderer& renderer, const XpUiCommand* commands, const Receipt& receipt,
                          DescribeSleepLeaf describe, DetachedRows& out) {
  return captureListOperands(renderer, commands, receipt.commands, receipt, receipt.source.owner, describe, out,
                             nullptr, nullptr, 0);
}
#endif
