#include <FreeInkUICore.h>
#include <xp_app.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <memory>
#include <string>

#include "../h4/Layout.h"

// The two runners share the same native predecessor and pixel operation tables.
extern "C" void note(const char*, int = 0);
extern "C" void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** ops) {
  rows->take(*owner, *ops);
}

static std::string scenario;
static int deny, attempts, builds;
static DetachedRows output, parent;
static uint8_t strip;
static void pixels(DetachedRows& out) {
  static constexpr DetachedRows::Operations ops{[](void*, int y, int n) -> const uint8_t* {
                                                  assert(y == 7 && n == 1);
                                                  strip = 73;
                                                  return &strip;
                                                },
                                                [](void*) { note("drop-pixels"); },
                                                nullptr,
                                                nullptr,
                                                [](void*) { return &strip; },
                                                [](void*) -> size_t { return 192; }};
  out.adopt(nullptr, ops);
}
extern "C" DetachedRows* newPixels() {
  pixels(output);
  return &output;
}
extern "C" DetachedRows* start(const char* name, int failure) {
  assert(!parent && !output);
  scenario = name;
  deny = failure;
  attempts = builds = 0;
  static constexpr DetachedRows::Operations repeat{[](void*, int, int) -> const uint8_t* { abort(); },
                                                   [](void*) { note("drop-parent"); },
                                                   [](void*) {
                                                     note("prepare-parent");
                                                     return scenario != "parent-fail";
                                                   },
                                                   [](void*) { note("discard-parent"); }};
  static constexpr DetachedRows::Operations once{repeat.band, repeat.release};
  if (scenario == "once") parent.adopt(nullptr, once);
  if (scenario == "layer" || scenario == "parent-fail" || scenario == "second-fail" || scenario == "stale" ||
      scenario == "retained")
    parent.adopt(nullptr, repeat);
  return &parent;
}
extern "C" bool repeatable() { return !parent || parent.canReleasePixels(); }

static bool permit() {
  note("allocate", ++attempts);
  return attempts != deny;
}
template <class T, class... Args>
std::unique_ptr<T> makeUniqueNoThrow(Args&&... args) {
  if constexpr (std::is_same_v<T, char[]> || std::is_same_v<T, XpUiCommand[]>) note("length", (args + ...));
  if (!permit()) return {};
  return std::make_unique<T>(std::forward<Args>(args)...);
}

static const char ROM[] = "ROM";
static bool esp_ptr_in_drom(const char* s) { return s == ROM; }
class GfxRenderer {
 public:
  using Orientation = int;
  std::array<int, 4> clip{};
  auto getClipRect() { return clip; }
  void setClipRect(int x, int y, int w, int h) { clip = {x, y, w, h}; }
  int angle = 1;
  const PresentationSource* current = nullptr;
  auto presentationSource() const { return current; }
  int getOrientation() const { return angle; }
  void setOrientation(int value) { note("angle", angle = value); }
  GfxRenderer& getFontMap() { return *this; }
  int raw() { return 0; }
};
static GfxRenderer renderer;
struct UiPlanMetrics {
  explicit UiPlanMetrics(int) {}
};
namespace freeink::ui {
struct GfxRendererTarget {
  explicit GfxRendererTarget(GfxRenderer&) {}
};
}  // namespace freeink::ui
struct RecordingUiTarget {
  freeink::ui::GfxRendererTarget& target;
  GfxRenderer& gfx;
  void bitmap(freeink::ui::Rect, freeink::ui::BitmapRef bitmap, freeink::ui::BitmapMode, freeink::ui::Paint paint,
              freeink::ui::Rotation) {
    note("icon", bitmap.width);
    note("clip", gfx.clip[0]);
    note("white", paint.color == freeink::ui::Color::White);
  }
};
class OptionPopup {
 public:
  std::string label;
};
class SavedOptionDialog {
 public:
  std::string label;
  static std::unique_ptr<SavedOptionDialog> capture(const OptionPopup& widget) {
    if (!permit() || !permit()) return {};
    return std::make_unique<SavedOptionDialog>(widget.label);
  }
};
struct HeaderSample {
  int battery;
};
struct ListBandPresentation {
#include "receipt.inc"
  static XpUiRect inside(XpUiRect clip, XpUiRect rect) {
    clip.x = std::max(clip.x, rect.x);
    return clip;
  }
  template <class Paint>
  bool stamp(Paint paint, void* arg, const XpUiCommand& c, XpUiRect clip) {
    paint(arg, nullptr, &c, clip);
    assert(renderer.clip[0] == 0);
    return true;
  }
  const XpUiScene& scene;
  ListBandPresentation(GfxRenderer&, const XpUiScene& s) : scene(s) { note("frame", ++builds); }
  void useDetachedUnderlay(DetachedRows&) { note("underlay"); }
  const Receipt* history = nullptr;
  void replay(const Receipt& receipt, bool standalone) {
    assert(!receipt.source.owner && !receipt.source.replay);
    history = &receipt;
    note("replay", standalone);
    note("battery", receipt.status.battery);
  }
  template <class Freeze>
  bool prepare(XpUiPaint p, Freeze freeze, bool) {
    assert(scene.generation == 1 && scene.command_count == 11);
    assert(!p.resource_valid(p.context, 0, 1) && !p.resource_valid(p.context, 11, 1) &&
           !p.resource_valid(p.context, 1, 2));
    for (unsigned i = 0; i < scene.command_count; ++i) {
      auto& c = scene.commands[i];
      note("command", c.kind);
      if (c.kind == XP_UI_CLEAR) continue;
      note("resource", c.resource);
      if (!p.resource_valid(p.context, c.resource, c.generation) || !freeze(p.context, *this, c, {2, 0, 20, 20}))
        return false;
    }
    for (auto& popup : history->popups) {
      if (popup.kind == Popup::Kind::SavedOptions) note(popup.saved->label.c_str(), popup.value);
      if (popup.kind == Popup::Kind::Message) note(popup.message, popup.value);
    }
    return true;
  }
  bool prepareSavedReaderDialog(const SavedOptionDialog& d, int selection) {
    note(d.label.c_str(), selection);
    return scenario != "dialog-fail";
  }
  bool reproducesOriginal() {
    note("verify");
    return scenario != "digest" && !(scenario == "second-fail" && builds == 2);
  }
  static bool deliver(std::unique_ptr<ListBandPresentation>, void*, void*, DetachedRows* out) {
    note("deliver");
    pixels(*out);
    return true;
  }
  bool qrModules(XpUiRect, XpUiRect, const uint8_t* data, size_t n, int modules) {
    assert(n == 3 && !data[1] && !data[n]);
    note("qr", modules);
    note("binary", data[0] * 256 + data[2]);
    return true;
  }
  bool text(const XpUiCommand&, XpUiRect, const char* s) {
    note(s);
    return true;
  }
  bool screenHeader(const XpUiCommand&, XpUiRect, const char* a, const char* b, bool back) {
    note(a, back);
    assert(b == ROM);
    note(b);
    return true;
  }
  bool footer(const XpUiCommand&, XpUiRect, std::array<const char*, 4> labels) {
    for (auto* s : labels) note(s ? s : "-");
    return true;
  }
};
#include "sleep.inc"

struct Activity {
  char title[8] = "Header", caption[8] = "Next", data[4] = {3, 0, 9, 42};
};
static bool describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& a = *static_cast<Activity*>(raw);
  note("describe", c.resource);
  using K = SleepListLeaf::Kind;
  static constexpr K kinds[] = {K::Header,   K::Text,          K::Footer, K::Qr,   K::Bytes,
                                K::Prepared, K::PreparedBytes, K::Custom, K::Icon, K::SceneClippedIcon};
  leaf.kind = kinds[c.font];
  leaf.labels[0] = a.caption;
  switch (leaf.kind) {
    case K::Header:
      leaf.labels[0] = a.title;
      leaf.labels[1] = ROM;
      leaf.back = true;
      break;
    case K::Text:
      break;
    case K::Footer:
      leaf.labels[1] = ROM;
      leaf.labels[3] = a.title;
      break;
    case K::Qr:
      leaf.qr = {3, 21};
      leaf.labels[0] = scenario == "missing" ? nullptr : a.data;
      break;
    case K::Bytes:
      leaf.bytes = {3, 2};
      leaf.labels[0] = a.data;
      break;
    case K::Prepared:
    case K::PreparedBytes:
      if (leaf.kind == K::PreparedBytes) leaf.labels[0] = a.data;
      leaf.prepared = {[](GfxRenderer&, const XpUiCommand& cmd, const SleepListLeaf& l) -> void* {
                         note("acquire", cmd.resource);
                         if (l.kind == K::PreparedBytes && scenario == "acquire") return nullptr;
                         return const_cast<XpUiCommand*>(&cmd);
                       },
                       [](void* p) { note("release", static_cast<XpUiCommand*>(p)->resource); }, nullptr, 3, 2};
      break;
    case K::Custom:
      leaf.labels[0] = ROM;
      break;
    case K::Icon:
    case K::SceneClippedIcon:
      leaf.labels[0] = nullptr;
      leaf.icon.width = 17;
      break;
  }
  leaf.custom = [](GfxRenderer&, ListBandPresentation&, const XpUiCommand& cmd, XpUiRect clip, const SleepListLeaf& l) {
    note("custom", clip.x);
    if (l.needsPreparation()) assert(l.prepared.owner == &cmd);
    auto* s = l.labels[0];
    if (l.kind == K::Bytes || l.kind == K::PreparedBytes) {
      assert(!s[1] && !s[3]);
      note("binary", s[0] * 256 + s[2]);
      note("offset", l.kind == K::Bytes ? l.bytes.visibleTextOffset : l.prepared.visibleTextOffset);
    } else
      note(s);
    return scenario != "record";
  };
  return scenario != "describe" || c.font != 4;
}

extern "C" DetachedRows* capture(const XpUiCommand* commands, uint16_t count, uint16_t capacity) {
  using List = ListBandPresentation;
  Activity activity;
  OptionPopup option{"List"}, dialog{"Reader"};
  List::Receipt receipt{};
  receipt.source = {&activity, [](void*, PresentationSource::Use, void*, DetachedRows*, bool) -> bool { abort(); }};
  receipt.commands = count;
  receipt.status.battery = 83;
  if (scenario != "suspended") receipt.popups[0] = {{"Wait"}, -7, List::Popup::Kind::Message};
  receipt.popups[1] = {
      {.options = &option}, 1, scenario == "popup" ? List::Popup::Kind::Progress : List::Popup::Kind::Options};
  auto other = receipt.source;
  renderer.angle = 1;
  renderer.current =
      (scenario == "stale" || scenario == "network-stale" || scenario == "suspended") ? &other : &receipt.source;
  bool ok;
  if (scenario == "suspended")
    ok = captureListOperands(renderer, commands, receipt.commands, receipt, receipt.source.owner, describe, output,
                             nullptr, nullptr, 0);
  else if (scenario.starts_with("network")) {
    XpUiScene scene{commands, nullptr, nullptr, 1, capacity, 0, 0, XP_UI_NONE, 0};
    ok = captureNetworkSleepList(renderer, scene, receipt, &activity, describe, output);
  } else
    ok = captureSleepList(renderer, commands, capacity, receipt, &activity, describe, output, &parent, &dialog, 2);
  assert(ok == bool(output) && renderer.angle == 1);
  renderer.angle = 3;
  renderer.current = nullptr;
  return &output;
}
extern "C" void finish() {
  assert(renderer.angle == 3 || builds == 0);
  parent.reset();
  assert(!output);
}
