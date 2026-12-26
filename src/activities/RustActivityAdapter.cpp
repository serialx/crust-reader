#include "RustActivityAdapter.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern GfxRenderer renderer;
#endif

// Legacy facades survive only in the native host oracles.
#ifndef ARDUINO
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

#endif  // !ARDUINO

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern "C" const PresentationSource* xp_native_recorded_source() { return renderer.presentationSource(); }
#endif
