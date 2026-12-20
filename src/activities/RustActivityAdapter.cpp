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

namespace {
bool describeRemapCaption(const XpUiCommand& command, const char* text, SleepListLeaf& leaf) {
  leaf.kind = SleepListLeaf::Kind::Custom;
  leaf.labels[0] = text;
  leaf.iconId = command.resource;
  leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                   const SleepListLeaf& leaf) {
    struct Caption {
      GfxRenderer& renderer;
      const SleepListLeaf& leaf;
    } caption{renderer, leaf};
    return frame.stamp(
        [](void* raw, const XpGlyphTarget*, const XpUiCommand* cmd, XpUiRect) {
          auto& data = *static_cast<Caption*>(raw);
          const auto r = cmd->rect;
          const Rect bounds{r.x, r.y, r.w, r.h};
          if (data.leaf.iconId == 0x80000004u)
            GUI.drawSubHeader(data.renderer, bounds, data.leaf.labels[0]);
          else
            GUI.drawHelpText(data.renderer, bounds, data.leaf.labels[0]);
        },
        &caption, c, clip);
  };
  return text != nullptr;
}
}  // namespace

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

namespace {
struct RecordedList {
  ListBandPresentation::Receipt receipt;
  ListBandPresentation::Freeze freeze;
  XpUiCommand* commands;
  DescribeSleepLeaf describe;
};
static_assert(alignof(RecordedList) <= alignof(XpUiCommand));
constexpr auto slots = (sizeof(RecordedList) + sizeof(XpUiCommand) - 1) / sizeof(XpUiCommand);

bool describePaintedRow(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  const auto& list = *static_cast<const XpPaintedList*>(raw);
  if (c.resource == 0x80000001u) {
    leaf.kind = SleepListLeaf::Kind::Header;
    leaf.labels[0] = list.title;
    leaf.labels[1] = list.trailing;
    leaf.back = true;
    return list.title;
  }
  if (c.resource == 0x80000002u) {
    leaf.kind = SleepListLeaf::Kind::Footer;
    std::copy_n(list.footer, 4, leaf.labels);
    return true;
  }
  if (list.preview && c.resource == 0x80000003u) {
    leaf.kind = SleepListLeaf::Kind::Bytes;
    leaf.labels[0] = reinterpret_cast<const char*>(list.preview);
    leaf.bytes.size = sizeof(*list.preview);
    leaf.custom = freezeStatusPreview;
    return true;
  }
  if (list.remap_captions && c.resource >= 0x80000004u && c.resource <= 0x80000007u)
    return describeRemapCaption(c, list.remap_captions[c.resource - 0x80000004u], leaf);
  const auto index = (c.resource - 1u) / 4;
  if (index >= list.count) return false;
  const auto& row = list.rows[index];
  switch ((c.resource - 1u) % 4) {
    case 0:
      leaf.labels[0] = row.label;
      break;
    case 1:
      leaf.labels[0] = row.subtitle;
      break;
    case 2:
      leaf.labels[0] = row.value;
      break;
    case 3:
      if (!row.icon || row.icon > 6 || c.kind != XP_UI_BITMAP) return false;
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = {XP_READER_ICONS.settings32[row.icon - 1], 32, 32, freeink::ui::BitmapFormat::Mask1};
      return true;
  }
  return leaf.labels[0];
}

bool freezePaintedRow(void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  // Replay prepares a fresh frame before recording the popup over this list.
  const auto& list = *static_cast<const XpPaintedList*>(raw);
  // The title enters the font loader. Bypass the detached leaf scratch on
  // this deep path. Replay uses the same frame-owned header sample.
  if (c.resource == 0x80000001u) {
    if (list.section) frame.popupUnderlay = ListBandPresentation::PopupUnderlay::Settings;
    return list.title && frame.screenHeader(c, clip, list.title, list.trailing, true);
  }
  if (list.preview && !frame.savedHeader() && c.resource == 0x80000003u)
    return frame.statusPreview(c, clip, 40, list.preview);
  if (list.section) frame.popupUnderlay = ListBandPresentation::PopupUnderlay::Settings;
  SleepListLeaf leaf;
  return describePaintedRow(raw, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
}

XpUiPaint paintedResources(void* raw) {
  return {raw, nullptr, nullptr, [](void*, uint32_t id, uint32_t gen) -> uint8_t { return gen == 1 && id; }, nullptr};
}

// Only preparePaintedList installs this descriptor. All other records belong to native adapters.
bool validRecord(const RecordedList& record) {
  if (record.describe != describePaintedRow) return true;
  const auto& list = *static_cast<const XpPaintedList*>(record.receipt.source.owner);
  return list.commands == record.commands && record.receipt.commands + slots <= list.capacity &&
         &record == reinterpret_cast<const RecordedList*>(list.commands + list.capacity - slots);
}
}  // namespace

bool RustActivityAdapter::replayList(const XpUiBuffer& buffer, const ListBandPresentation::Receipt& receipt,
                                     ListBandPresentation::Freeze freeze, PresentationSource::Use use, void* context,
                                     DetachedRows* serial) {
  return replayFrame(renderer, buffer, receipt, rustResources(), freeze, use, context, serial);
}

bool RustActivityAdapter::preparePaintedList(ListBandPresentation& frame, const XpUiScene& scene, XpPaintedList& list) {
  static_assert(sizeof(XpPaintedList) == 48);
  static_assert(slots == 2);  // settings/painted.rs reserves the preview receipt.
  if (!list.commands || scene.commands != list.commands || !scene.command_count ||
      scene.command_count > list.capacity || scene.text_len || !list.title || (list.count && !list.rows))
    return false;
  if (!list.remap_captions) {
    auto* hints = list.footer;
    const auto mapped = mappedInputManager.mapLabels(hints[0], hints[1], hints[2], hints[3]);
    list.footer[0] = mapped.btn1;
    list.footer[1] = mapped.btn2;
    list.footer[2] = mapped.btn3;
    list.footer[3] = mapped.btn4;
  }
  const bool record = scene.command_count + slots <= list.capacity;
  if (record) {
    auto* saved = ::new (list.commands + list.capacity - slots) RecordedList{
        {{&list, replayRecordedList}, {}, 0, scene.command_count}, freezePaintedRow, list.commands, describePaintedRow};
    frame.record(saved->receipt);
  }
  if (list.section) frame.popupUnderlay = ListBandPresentation::PopupUnderlay::Settings;
  if (!frame.prepare(paintedResources(&list), freezePaintedRow, record) || !frame.install()) return false;
  list.preview_installed = frame.preview.capture != nullptr;
  if (list.preview_installed) frame.sampleStatus();
  return list.preview || !record || frame.listWindow(WindowScreen::PopupUnderlay);
}

bool RustActivityAdapter::captureDialogUnderlay(const PresentationSource* source, DetachedRows& out) {
  if (!source || !source->owner || source->replay != replayRecordedList) return false;
  const auto& record = *reinterpret_cast<const RecordedList*>(source);
  return record.describe && validRecord(record) &&
         captureSuspendedList(::renderer, record.commands, record.receipt, record.describe, out);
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

void RustActivityAdapter::forgetListPresentation() {
  auto* source = renderer.presentationSource();
  if (source && source->owner == this) renderer.forgetPresentation(source);
}

bool RustActivityAdapter::replayRecordedList(void* raw, PresentationSource::Use use, void* context,
                                             DetachedRows* detached, bool repeat) {
  const auto* source = ::renderer.presentationSource();
  if (!raw || !source || source->owner != raw || source->replay != replayRecordedList) return false;
  const auto& record = *reinterpret_cast<const RecordedList*>(source);
  if (!validRecord(record)) return false;
  if (repeat && detached && record.describe &&
      captureSleepList(::renderer, record.commands, record.receipt.commands, record.receipt, raw, record.describe,
                       *detached))
    return true;
  const XpUiBuffer arena{record.commands, nullptr, record.receipt.commands, 0};
  UiPlanMetrics metrics(::renderer.getFontMap().raw());
  if (record.describe == describePaintedRow)
    return replayFrame(::renderer, arena, record.receipt, paintedResources(raw), record.freeze, use, context, detached);
  auto& owner = *static_cast<RustActivityAdapter*>(raw);
  return owner.replayList(arena, record.receipt, record.freeze, use, context, detached);
}

void RustActivityAdapter::renderBandList(ListBandPresentation::Freeze freeze, ListBandPresentation::Receipt* receipt,
                                         PresentationSource::Replay replay,
                                         const std::unique_ptr<XpUiCommand[]>* commands, const uint16_t* capacity,
                                         DescribeSleepLeaf describe) {
  if (receipt)
    renderer.forgetPresentation(&receipt->source);
  else if (commands)
    forgetListPresentation();
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    return;
  }
  if (commands && capacity) {
    if (scene.commands && !scene.text_len && scene.commands == commands->get() &&
        scene.command_count + slots <= *capacity) {
      auto* saved = ::new (commands->get() + *capacity - slots) RecordedList{};
      saved->commands = commands->get();
      saved->freeze = freeze;
      saved->describe = describe;
      receipt = &saved->receipt;
      replay = replayRecordedList;
    }
  }
  const auto windows = commands ? WindowScreen::PopupUnderlay : WindowScreen::List;
  if (!tryBandList(scene, freeze, receipt, replay, windows)) paintRustScene(scene);
}
#endif
