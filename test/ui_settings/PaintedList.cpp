// Test double for the renderer. Production code chooses the owner, registers the receipt and replays it.
#include <xp_ui_settings.h>

#include <algorithm>
#include <cassert>
#include <cstring>
#include <memory>

struct DetachedRows {};
struct PresentationSource {
  using Use = void (*)(void*, void*);
  using Replay = bool (*)(void*, Use, void*, DetachedRows*, bool);
  void* owner;
  Replay replay;
};
struct GfxRenderer {
  const PresentationSource* active{};
  auto presentationSource() { return active; }
  auto& getFontMap() { return *this; }
  int raw() { return 0; }
} renderer;
struct UiPlanMetrics {
  explicit UiPlanMetrics(int) {}
};
struct {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) { return {d, b, c, a}; }
} mappedInputManager;
namespace freeink::ui {
enum class BitmapFormat { Mask1 };
}
struct {
  const uint8_t* settings32[6];
} XP_READER_ICONS;
struct StatusPreviewSample {
  int padding{};
};
struct ListBandPresentation;
struct SleepListLeaf {
  enum class Kind { Text, Header, Footer, Icon, Bytes } kind = Kind::Text;
  const char* labels[4]{};
  bool back{};
  struct {
    size_t size;
  } bytes;
  bool (*custom)(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect, const SleepListLeaf&);
  struct {
    const uint8_t* data;
    int width, height;
    freeink::ui::BitmapFormat format;
  } icon;
};
using DescribeSleepLeaf = bool (*)(void*, const XpUiCommand&, SleepListLeaf&);
enum class WindowScreen { PopupUnderlay };
bool reject, exhaust, detach, reproduce = true;
int deliveries, captured, attempts;
struct ListBandPresentation {
  struct Receipt {
    PresentationSource source;
    int geometry, first;
    uint16_t commands;
  };
  enum class PopupUnderlay { None, Settings } popupUnderlay{};
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  const XpUiScene& scene;
  Receipt* saved{};
  ListBandPresentation(GfxRenderer&, const XpUiScene& s) : scene(s) {}
  void record(Receipt& r) { saved = &r; }
  bool prepare(const XpUiPaint& p, Freeze f, bool) {
    for (unsigned i = 1; i < scene.command_count; i++) {
      const auto& c = scene.commands[i];
      if (!p.resource_valid(p.context, c.resource, 1) || !f(p.context, *this, c, {})) return false;
    }
    return true;
  }
  bool install() { return !reject; }
  bool listed{};
  bool listWindow(WindowScreen) {
    listed = true;
    return true;
  }
  bool screenHeader(const XpUiCommand&, XpUiRect, const char* title, const char*, bool back) { return title && back; }
  bool frozen{};
  XpUiPreviewDraw preview{};
  void sampleStatus() { assert(preview.capture->padding == 40); }
  void replay(const Receipt&) { frozen = true; }
  const ListBandPresentation* savedHeader() const { return frozen ? this : nullptr; }
  bool statusPreview(const XpUiCommand&, XpUiRect, int padding, StatusPreviewSample* sample) {
    preview.capture = sample;
    sample->padding = padding;
    return true;
  }
  bool reproducesOriginal() { return reproduce; }
  static bool deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use, void* context,
                      DetachedRows*) {
    assert(frame->popupUnderlay == *static_cast<const PopupUnderlay*>(context));
    ++deliveries;
    return true;
  }
};
template <class T>
std::unique_ptr<T> makeUniqueNoThrow(GfxRenderer& r, const XpUiScene& s) {
  return exhaust ? nullptr : std::make_unique<T>(r, s);
}
bool freezeStatusPreview(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect, const SleepListLeaf& leaf) {
  return leaf.bytes.size == sizeof(StatusPreviewSample) &&
         reinterpret_cast<const StatusPreviewSample*>(leaf.labels[0])->padding == 40;
}
bool freezeListLeaf(GfxRenderer& r, ListBandPresentation& f, const XpUiCommand& c, XpUiRect clip,
                    const SleepListLeaf& leaf) {
  if (leaf.kind == SleepListLeaf::Kind::Bytes) return leaf.custom(r, f, c, clip, leaf);
  return leaf.kind == SleepListLeaf::Kind::Icon || leaf.labels[0];
}
bool captureSleepList(GfxRenderer&, const XpUiCommand*, unsigned, const ListBandPresentation::Receipt&, void*,
                      DescribeSleepLeaf, DetachedRows&) {
  ++attempts;
  return detach;
}
bool captureSuspendedList(GfxRenderer&, const XpUiCommand* commands, const ListBandPresentation::Receipt& r,
                          DescribeSleepLeaf describe, DetachedRows&) {
  SleepListLeaf leaf;
  ++captured;
  return !reject && describe(r.source.owner, commands[2], leaf) && !strcmp(leaf.labels[0], "last");
}
struct RustActivityAdapter {
  static bool replayFrame(GfxRenderer&, const XpUiBuffer&, const ListBandPresentation::Receipt&, const XpUiPaint&,
                          ListBandPresentation::Freeze, PresentationSource::Use, void*, DetachedRows*);
  static bool preparePaintedList(ListBandPresentation&, const XpUiScene&, XpPaintedList&, PresentationSource::Replay);
  static bool deliverPaintedList(const XpUiScene&, XpPaintedList&, PresentationSource::Use, void*, DetachedRows*, bool);
  static bool captureDialogUnderlay(const PresentationSource*, DetachedRows&);
};
bool describeRemapCaption(const XpUiCommand&, const char* text, SleepListLeaf& leaf) {
  leaf.labels[0] = text;
  return text != nullptr;
}
#include "binding.inc"
#include "methods.inc"
static_assert(sizeof(ListBandPresentation::Receipt) == 32);
extern "C" bool prepare(XpPaintedList*, const XpUiScene*);
extern "C" const PresentationSource* parent(const PresentationSource*);
static ListBandPresentation* painting;
extern "C" void* xp_native_simple_band_prepare(uint8_t screen, const void*, size_t, const XpUiScene* view, const void*,
                                               SimpleBinding* binding) {
  assert(screen == 14);
  auto& list = *static_cast<XpPaintedList*>(binding->slot);
  if (auto* rows = binding->delivery) {
    assert(view->generation == 1 && view->commands == list.commands && !view->text && !view->refresh);
    rows->delivered =
        RustActivityAdapter::deliverPaintedList(*view, list, rows->visit, rows->context, rows->out, rows->repeat);
    return nullptr;
  }
  return RustActivityAdapter::preparePaintedList(*painting, *view, list, binding->replay) ? painting : nullptr;
}

int main() {
  alignas(8) XpUiCommand commands[48]{};
  XpUiSettingsRow rows[25]{};
  rows[24].label = "last";
  commands[0].kind = XP_UI_CLEAR;
  commands[1].resource = 0x80000001u;
  commands[2].resource = 97;
  commands[3].resource = 0x80000002u;
  XpUiScene scene{commands, nullptr, nullptr, 1, 4};
  XpPaintedList list{commands, rows, "title", nullptr, {"one", "two", "three", "four"}, 48, 25, 1};
  using Host = RustActivityAdapter;
  ListBandPresentation frame(renderer, scene);
  DetachedRows out;
  assert(!Host::captureDialogUnderlay(nullptr, out));
  assert(!parent(nullptr));
  auto paint = [&](ListBandPresentation& f, const XpUiScene& view, XpPaintedList& owner) {
    painting = &f;
    return prepare(&owner, &view);
  };
  scene.text_len = 1;
  assert(!paint(frame, scene, list));
  scene.text_len = 0;
  commands[2].resource = 101;
  assert(!paint(frame, scene, list));
  commands[2].resource = 97;
  reject = true;
  assert(!paint(frame, scene, list));
  assert(!renderer.active);
  reject = false;
  assert(paint(frame, scene, list));
  assert(frame.popupUnderlay == ListBandPresentation::PopupUnderlay::Settings);
  assert(!strcmp(list.footer[0], "four"));
  auto* source = &frame.saved->source;
  assert(source->owner == &list && source->replay && parent(source) == source);
  auto replay = [&] { return source->replay(&list, nullptr, &frame.popupUnderlay, &out, true); };
  assert(!replay() && Host::captureDialogUnderlay(source, out));
  reject = true;
  assert(!Host::captureDialogUnderlay(source, out));
  reject = false;
  renderer.active = source;
  assert(!source->replay(rows, nullptr, nullptr, &out, true));
  const auto visit = [](void*, void*) {};
  assert(!source->replay(nullptr, visit, nullptr, nullptr, false));
  assert(!source->replay(&list, nullptr, nullptr, nullptr, false));
  assert(!source->replay(&list, visit, nullptr, &out, true));
  PresentationSource wrong{&list, nullptr};
  renderer.active = &wrong;
  assert(!replay() && !parent(&wrong));
  wrong.replay = [](void*, PresentationSource::Use, void*, DetachedRows*, bool) { return false; };
  assert(!replay() && !parent(&wrong));
  wrong.replay = source->replay;
  assert(!replay() && !parent(&wrong));
  renderer.active = source;
  list.commands = commands + 1;
  assert(!replay() && !parent(source));
  list.commands = commands;
  frame.saved->commands++;
  assert(!replay() && attempts == 0);
  frame.saved->commands--;
  list.capacity--;
  assert(!replay() && !parent(source) && !Host::captureDialogUnderlay(source, out));
  list.capacity++;
  assert(attempts == 0 && captured == 2);
  exhaust = true;
  assert(!replay() && attempts == 1 && deliveries == 0);
  exhaust = false;
  reproduce = false;
  assert(!replay() && attempts == 2 && deliveries == 0);
  reproduce = true;
  assert(replay() && attempts == 3 && deliveries == 1);
  detach = true;
  assert(replay() && attempts == 4 && deliveries == 1);
  renderer.active = nullptr;
  assert(!replay());
  list.section = 0;
  ListBandPresentation bluetooth(renderer, scene);
  assert(paint(bluetooth, scene, list));
  assert(bluetooth.popupUnderlay == ListBandPresentation::PopupUnderlay::None);
  renderer.active = &bluetooth.saved->source;
  assert(source == renderer.active);
  assert(source->replay(&list, visit, &bluetooth.popupUnderlay, nullptr, false));
  assert(deliveries == 2);
  renderer.active = nullptr;
  const char* captions[] = {"prompt", "duplicate", "reset", "cancel"};
  list.remap_captions = captions;
  list.footer[0] = "physical";
  commands[2].resource = 0x80000004u;
  ListBandPresentation remap(renderer, scene);
  assert(paint(remap, scene, list));
  assert(!strcmp(list.footer[0], "physical"));
  SleepListLeaf leaf;
  for (unsigned i = 0; i < 4; i++) {
    commands[2].resource = 0x80000004u + i;
    assert(describePaintedRow(&list, commands[2], leaf) && leaf.labels[0] == captions[i]);
  }
  commands[2].resource = 97;
  list.remap_captions = nullptr;
  StatusPreviewSample sample;
  list.preview = &sample;
  commands[2].resource = 0x80000003u;
  // Fill the status scene up to the reserved tail. It must still publish
  // the sample for popup replay, without enabling list-window updates.
  list.capacity = scene.command_count + slots;
  ListBandPresentation status(renderer, scene);
  assert(paint(status, scene, list));
  assert(status.saved && !status.listed && sample.padding == 40 && list.preview_installed);
  status.replay(*status.saved);
  sample.padding = 0;
  assert(!freezePaintedRow(&list, status, commands[2], {}));
  sample.padding = 40;
  assert(freezePaintedRow(&list, status, commands[2], {}));
  commands[2].resource = 97;
  list.preview = nullptr;
  ListBandPresentation tight(renderer, scene);
  list.capacity = 4;
  assert(paint(tight, scene, list) && !tight.saved);
}
