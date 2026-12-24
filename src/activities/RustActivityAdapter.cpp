#include "RustActivityAdapter.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <xp_ui_reader_chrome.h>
#include <xp_ui_settings.h>

#include "components/StatusPreviewSample.h"
#include "components/UITheme.h"
#include "reader/ReaderChromeListActivity.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
#endif

#include "components/RustInputSnapshot.h"

RustActivityAdapter::RustActivityAdapter(const char* name, GfxRenderer& renderer, MappedInputManager& input)
    : Activity(name, renderer, input) {}

RustActivityAdapter::ModelLock::ModelLock(RustActivityAdapter& owner) : mutex(owner.modelMutex) {
  taskENTER_CRITICAL(&mutex);
}

RustActivityAdapter::ModelLock::~ModelLock() { taskEXIT_CRITICAL(&mutex); }

XpUiMetrics RustActivityAdapter::rustMetrics() const {
  return {
      &renderer,
      [](void* context, int32_t font, const uint8_t* text, uint16_t length, uint8_t style) {
        const auto provider = static_cast<GfxRenderer*>(context)->textProvider();
        return xp_native_width(&provider, font, text, length, style, -1);
      },
      [](void* context, int32_t font) -> int32_t { return static_cast<GfxRenderer*>(context)->getLineHeight(font); }};
}

#if !FREEINK_BAND_ONLY
bool RustActivityAdapter::drawProgressWindow(XpUiScene scene, const XpUiPaint& paint, XpUiRect region) const {
  if (!region.h) return renderer.drawUiScene(scene, &paint);
  // Clear bypasses clipping, so replace the full-plane clear with a bounded fill.
  if (scene.command_count && scene.commands[0].kind == XP_UI_CLEAR) {
    ++scene.commands;
    --scene.command_count;
  }
  const auto saved = renderer.getClipRect();
  renderer.setClipRect(region.x, region.y, region.w, region.h);
  renderer.fillRect(region.x, region.y, region.w, region.h, false);
  const bool ok = renderer.drawUiScene(scene, &paint);
  renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
  return ok;
}
#endif

bool RustActivityAdapter::paintRustScene(const XpUiScene& scene, bool publish) {
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath()) {
    rejectRustScene();
    return false;
  }
#endif
  const auto resources = rustResources();
  if (!renderer.drawUiScene(scene, &resources)) {
    LOG_ERR("RUI", "Invalid scene in %s", name.c_str());
    rejectRustScene();
    return false;
  }
  finishPaintedScene(scene, publish);
  return true;
}

void RustActivityAdapter::finishPaintedScene(const XpUiScene& scene, bool publish) {
  if (publish) publishRustScene(scene);
  switch (static_cast<XpUiRefresh>(scene.refresh)) {
    case XP_UI_NONE:
      break;
    case XP_UI_FAST:
      renderer.displayBuffer(HalDisplay::FAST_REFRESH);
      break;
    case XP_UI_HALF:
      renderer.displayBuffer(HalDisplay::HALF_REFRESH);
      break;
    case XP_UI_FULL:
      renderer.displayBuffer(HalDisplay::FULL_REFRESH);
      break;
  }
}

void RustActivityAdapter::render(RenderLock&&) {
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    LOG_ERR("RUI", "Cannot build scene in %s", name.c_str());
    return;
  }
  paintRustScene(scene);
}

XpUiInput RustActivityAdapter::sampleRustInput() const { return rustInputSnapshot(mappedInput); }

void RustActivityAdapter::loop() {
  if (consumeRejectedInput()) return;
  auto input = sampleRustInput();
  XpUiEffect effect{};
  {
    ModelLock lock(*this);
    if (gate.failed) return;
    const auto interest = rustInterest(input.now_ms);
    if (!xp_ui_input_due(&interest, &input)) return;
    const auto* publication = rustPublication();
    if (publication && publication->ready &&
        (input.touch_flags & (XP_UI_TOUCH_PRESSED | XP_UI_TOUCH_RELEASED | XP_UI_TOUCH_HELD))) {
      XpUiInteraction hit{};
      if (xp_ui_hit(&publication->scene, input.touch_x, input.touch_y, 1, &hit)) {
        input.action = hit.action;
        input.value = hit.value;
      }
    }
    effect = updateRust(input);
  }
  if (rustSceneRejected()) {
    requestUpdate();
    return;
  }
  if (input.action && (input.touch_flags & XP_UI_TOUCH_RELEASED) && effect.kind == XP_UI_ACTIVATE)
    haptic_feedback::touchAction(false);
  if (effect.invalidate) requestUpdate();
  applyRustEffect(effect);
}

void RustActivityAdapter::publishRustScene(const XpUiScene& scene) {
  bool current;
  {
    ModelLock lock(*this);
    current = xp_ui_scene_gate_publish(&gate, rustSceneCurrent());
    if (current) {
      rustPublished();
      if (auto* publication = rustPublication()) {
        publication->scene = scene;
        publication->scene.commands = nullptr;
        publication->scene.command_count = 0;
        publication->scene.text = nullptr;
        publication->scene.text_len = 0;
        publication->ready = true;
      }
    } else if (auto* publication = rustPublication()) {
      publication->ready = false;
    }
  }
  if (!current) requestUpdate();
}

void RustActivityAdapter::rejectRustScene() {
  ModelLock lock(*this);
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath())
    xp_ui_scene_gate_reject_until_input(&gate);
  else
#endif
    xp_ui_scene_gate_reject(&gate);
  if (auto* publication = rustPublication()) publication->ready = false;
  rustSceneFailed();
}

bool RustActivityAdapter::rustSceneRejected() const {
  ModelLock lock(*const_cast<RustActivityAdapter*>(this));
  return gate.failed;
}

#if FREEINK_UC8253_RESIDENT_ONLY
bool RustActivityAdapter::rustSceneRetryQueued() const {
  ModelLock lock(*const_cast<RustActivityAdapter*>(this));
  return gate.failed == XP_UI_SCENE_RETRY_QUEUED;
}
#endif

bool RustActivityAdapter::consumeRejectedInput() {
  {
    ModelLock lock(*this);
    if (!gate.failed && !gate.suppressed_buttons && !gate.suppressed_contact) return false;
  }
  const auto input = sampleRustInput();
  bool retry, failed, consume;
  {
    ModelLock lock(*this);
    const auto admission = xp_ui_scene_gate_input(&gate, &input);
    consume = (admission & 1) != 0;
    retry = (admission & 2) != 0;
    failed = gate.failed != 0;
  }
  if (retry) requestUpdate();
  if (failed) cancelRejectedInput(input);
  return consume;
}

void RustActivityAdapter::cancelRejectedInput(const XpUiInput& input) {
  if (input.released & XP_UI_BACK) applyRustEffect(XpUiEffect{0, XP_UI_CANCEL, 0, {0, 0}});
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
[[gnu::noinline]] bool RustActivityAdapter::tryBandList(const XpUiScene& scene, ListBandPresentation::Freeze freeze) {
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame || !frame->prepare(rustResources(), freeze) || !frame->install()) return false;
  finishPaintedScene(scene, true);
  LOG_INF("FBF", "%s bands=%u", name.c_str(), frame->bands());
  return true;
}

[[gnu::noinline]] bool RustActivityAdapter::tryBandList(const XpUiScene& scene, ListBandPresentation::Freeze freeze,
                                                        ListBandPresentation::Receipt* receipt,
                                                        PresentationSource::Replay replay, WindowScreen screen,
                                                        RowCuts* cuts, XpChapterCuts* chapters) {
  if (!receipt) return tryBandList(scene, freeze);
  ListBandPresentation::Receipt committed{{this, replay}, {}, 0, scene.command_count};
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  if (receipt) frame->record(committed, cuts);
  frame->chapterCuts = chapters;
  if (!frame->prepare(rustResources(), freeze, true) || !frame->install() ||
      (screen != WindowScreen::None && !frame->listWindow(screen)))
    return false;
  finishPaintedScene(scene, true);
  if (receipt) {
    ::new (receipt) ListBandPresentation::Receipt(committed);
    renderer.publishPresentation(&receipt->source);
  }
  LOG_INF("FBF", "%s bands=%u", name.c_str(), frame->bands());
  return true;
}

bool RustActivityAdapter::replayFrame(GfxRenderer& renderer, const XpUiBuffer& buffer,
                                      const ListBandPresentation::Receipt& receipt, const XpUiPaint& paint,
                                      ListBandPresentation::Freeze freeze, PresentationSource::Use use, void* context,
                                      DetachedRows* serial) {
  if (renderer.presentationSource() != &receipt.source || !receipt.commands ||
      receipt.commands > buffer.command_capacity)
    return false;
  const XpUiScene scene{buffer.commands, nullptr, nullptr, 1, receipt.commands, 0, 0, XP_UI_NONE, 0};
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  frame->replay(receipt);
  if (!frame->prepare(paint, freeze, true) || !frame->reproducesOriginal()) return false;
  return ListBandPresentation::deliver(std::move(frame), use, context, serial);
}

extern "C" const PresentationSource* xp_native_recorded_source() { return renderer.presentationSource(); }

extern "C" bool xp_recorded_list_capture(const PresentationSource* source, DetachedRows* out);

bool RustActivityAdapter::captureDialogUnderlay(const PresentationSource* source, DetachedRows& out) {
  return xp_recorded_list_capture(source, &out);
}

void RustActivityAdapter::renderRowList(ReaderChromeCommands& commands, ListBandPresentation::Receipt& receipt,
                                        ListBandPresentation::Freeze freeze, PresentationSource::Replay replay,
                                        bool (*build)(RustActivityAdapter&, XpUiScene&, RowCuts*)) {
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (!metrics.active()) {
    renderBandList(freeze, &receipt, replay);
    return;
  }
  RowCuts cuts;
  if (renderer.presentationSource() == &receipt.source) cuts.read(commands.buffer().commands, receipt.commands);
  renderer.forgetPresentation(&receipt.source);
  XpUiScene scene{};
  if (!build(*this, scene, &cuts)) {
    rejectRustScene();
    return;
  }
  if (tryBandList(scene, freeze, &receipt, replay, WindowScreen::List, &cuts))
    cuts.save(commands.buffer().commands, scene.command_count);
  else
    paintRustScene(scene);
}

void RustActivityAdapter::renderBandList(ListBandPresentation::Freeze freeze, ListBandPresentation::Receipt* receipt,
                                         PresentationSource::Replay replay) {
  renderer.forgetPresentation(&receipt->source);
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    return;
  }
  if (!tryBandList(scene, freeze, receipt, replay, WindowScreen::List)) paintRustScene(scene);
}
#endif
