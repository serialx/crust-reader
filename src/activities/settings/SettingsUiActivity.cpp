#include "SettingsUiActivity.h"

#include <I18n.h>
#include <Memory.h>

#include "CrossPointSettings.h"
#include "StatusBarSettingsActivity.h"
#include "components/SimpleScreenPresentation.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

namespace fui = freeink::ui;

SettingsUiActivity::SettingsUiActivity(const char* name, GfxRenderer& renderer, MappedInputManager& input,
                                       XpUiSettingsKind kind)
    : RustActivityAdapter(name, renderer, input), kind(kind), textTarget(makeUiTarget(renderer)) {}

bool SettingsUiActivity::reserveCommands(uint16_t count) {
  if (commands && count <= commandCapacity) return true;
  if (count > 128) return false;
  commands.reset();
  commandCapacity = count;
  commands = makeUniqueNoThrow<XpUiCommand[]>(count);
  if (!commands) {
    LOG_ERR("RUI", "Cannot allocate %u command bytes", static_cast<unsigned>(count * sizeof(XpUiCommand)));
    return false;
  }
  commandCapacity = count;
  return true;
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool SettingsUiActivity::freezePreviewRow(void* owner, ListBandPresentation& frame, const XpUiCommand& c,
                                          XpUiRect clip) {
  auto& self = *static_cast<SettingsUiActivity*>(owner);
  SleepListLeaf leaf;
  return describeSleepRow(owner, c, leaf) && freezeListLeaf(self.renderer, frame, c, clip, leaf);
}

bool SettingsUiActivity::replayPreview(void* owner, PresentationSource::Use use, void* context, DetachedRows* rows,
                                       bool repeat) {
  auto& self = *static_cast<SettingsUiActivity*>(owner);
  const auto& receipt = self.preview.receipt;
  if (repeat && rows)
    return captureSleepList(self.renderer, self.commands.get(), self.commandCapacity, receipt, owner, describeSleepRow,
                            *rows);
  UiPlanMetrics metrics(self.renderer.getFontMap().raw());
  return self.replayList({self.commands.get(), nullptr, self.commandCapacity, 0}, receipt, freezePreviewRow, use,
                         context, rows);
}

void SettingsUiActivity::renderStatusPreview() {
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  forgetListPresentation();
  new (&building) Build{};
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    return;
  }
  struct Draw {
    SettingsUiActivity& owner;
    Preview result;
  } draw{*this, {{{this, replayPreview}, {}, 0, scene.command_count}, {}}};
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (frame) {
    frame->record(draw.result.receipt);
  }
  const auto capture = [](void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& draw = *static_cast<Draw*>(raw);
    if (c.resource == 0x80000003u)
      return frame.statusPreview(c, clip, StatusBarSettingsActivity::previewCaptionPadding, &draw.result.sample);
    return freezePreviewRow(&draw.owner, frame, c, clip);
  };
  if (!frame || !frame->collect(rustResources(), true) || !frame->freezeResources(capture, &draw) ||
      !frame->install()) {
    frame.reset();
    paintRustScene(scene);
    return;
  }
  finishPaintedScene(scene, true);
  new (&preview) Preview(draw.result);
  renderer.publishPresentation(&preview.receipt.source);
  LOG_INF("FBF", "%s bands=%u", name.c_str(), frame->bands());
}

bool SettingsUiActivity::describeSleepRow(void* owner, const XpUiCommand& command, SleepListLeaf& leaf) {
  auto& self = *static_cast<SettingsUiActivity*>(owner);
  switch (command.resource) {
    case 0x80000001u:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = self.headerTitle();
      leaf.labels[1] = self.headerTrailing();
      leaf.back = true;
      return true;
    case 0x80000002u: {
      const auto labels = self.footerLabels();
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = labels.btn1;
      leaf.labels[1] = labels.btn2;
      leaf.labels[2] = labels.btn3;
      leaf.labels[3] = labels.btn4;
      return true;
    }
    case 0x80000003u:
      leaf.kind = SleepListLeaf::Kind::Bytes;
      leaf.labels[0] = reinterpret_cast<const char*>(&self.preview.sample);
      leaf.bytes.size = sizeof(self.preview.sample);
      leaf.custom = freezeStatusPreview;
      return true;
  }
  if (command.kind == XP_UI_BITMAP) {
    const auto* row = self.rowAt((command.resource - 1) / 4);
    static constexpr const freeink::Icon* icons[] = {&icon_settings_32, &icon_smartphone_32, &icon_book_open_32,
                                                     &icon_pointer_32,  &icon_library_32,    &icon_wifi_32};
    if (!row || !row->icon || row->icon > std::size(icons)) return false;
    leaf.kind = SleepListLeaf::Kind::Icon;
    leaf.icon = fui::bitmapFromIcon(*icons[row->icon - 1]);
    return true;
  }
  leaf.labels[0] = self.text(command.resource);
  return leaf.labels[0] != nullptr;
}
#endif

void SettingsUiActivity::onEnter() {
  if (initializeUi() && kind != XP_UI_SETTINGS_SYNC) requestUpdate();
}

bool SettingsUiActivity::initializeUi() {
  Activity::onEnter();
  publication.ready = false;
  xp_ui_settings_list_init(&state, 0);
  // Small fixed menus reserve their row/chrome budget; measured overflow grows below.
  uint16_t initialCommands = 48;
  switch (kind) {
    case XP_UI_SETTINGS_SYNC:
      initialCommands = 8;
      break;
    case XP_UI_SETTINGS_HOME_BUTTON:
      initialCommands = 16;
      break;
    case XP_UI_SETTINGS_REMAP:
    case XP_UI_SETTINGS_CLOCK:
      initialCommands = 24;
      break;
    case XP_UI_SETTINGS_ROOT:
    case XP_UI_SETTINGS_STATUS_BAR:
      initialCommands = 32;
      break;
    case XP_UI_SETTINGS_SECTION:
    case XP_UI_SETTINGS_ABOUT:
    case XP_UI_SETTINGS_BLE:
    case XP_UI_SETTINGS_LAYOUTS:
    case XP_UI_SETTINGS_LANGUAGE:
    case XP_UI_SETTINGS_TIMEZONE:
      break;
  }
  if (!reserveCommands(initialCommands)) {
    onBackButton();
    return false;
  }
  return true;
}

void SettingsUiActivity::onExit() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
#endif
  publication.ready = false;
  commands.reset();
  commandCapacity = 0;
  Activity::onExit();
}

bool SettingsUiActivity::routingReady() const {
  ModelLock lock(*const_cast<SettingsUiActivity*>(this));
  return publication.ready;
}
bool SettingsUiActivity::uiSceneFailed() const { return rustSceneRejected(); }
void SettingsUiActivity::rustSceneFailed() {
  state.active = -1;
  state.pending_scroll = 0;
  state.last_repeat = 0;
  ++state.navigation_revision;
  longTouch = touchActivated = false;
}
int SettingsUiActivity::selectedIndex() const {
  ModelLock lock(*const_cast<SettingsUiActivity*>(this));
  return state.selected;
}
void SettingsUiActivity::selectIndex(int value) {
  ModelLock lock(*this);
  xp_ui_settings_list_select(&state, value, listCount());
}
void SettingsUiActivity::resetSelection(int value) {
  ModelLock lock(*this);
  const auto revision = state.navigation_revision;
  xp_ui_settings_list_init(&state, value);
  state.navigation_revision = revision + 1;
}
void SettingsUiActivity::resetUi() {
  ModelLock lock(*this);
  ++state.navigation_revision;
  publication.ready = false;
}
void SettingsUiActivity::setCheckboxRow(SettingsUiRow& row, bool checked) {
  row.toggle = true;
  row.toggleChecked = checked;
  row.value = nullptr;
}

void SettingsUiActivity::loop() {
  if (handleCustomInput()) return;
  longTouch = kind == XP_UI_SETTINGS_BLE && routingReady() && mappedInput.wasScreenLongPress(touchX, touchY);
  RustActivityAdapter::loop();
}

XpUiInterest SettingsUiActivity::rustInterest(uint32_t now) const {
  auto interest = xp_ui_settings_list_interest(&state, now);
  if (longTouch) {
    interest.held = 0;
    interest.deadline_enabled = 1;
    interest.deadline_ms = now;
  }
  return interest;
}

XpUiEffect SettingsUiActivity::updateRust(const XpUiInput& source) {
  XpUiInput input = source;
  touchActivated = false;
  if (publication.ready && input.touch_flags) {
    XpUiInteraction hit{};
    if (xp_ui_settings_hit(&publishedHits, input.touch_x, input.touch_y, &hit)) {
      input.action = hit.action;
      input.value = hit.value;
    }
  }
  if (longTouch) {
    XpUiInteraction hit{};
    if (!publication.ready || !xp_ui_settings_hit(&publishedHits, touchX, touchY, &hit)) return {};
    input.action = 2;
    input.value = hit.value;
  }
  const auto effect = xp_ui_settings_list_update(&state, &input, listCount());
  touchActivated = input.action && (input.touch_flags & XP_UI_TOUCH_RELEASED) && effect.kind == XP_UI_ACTIVATE;
  return effect;
}

void SettingsUiActivity::applyRustEffect(const XpUiEffect& effect) {
  if (effect.kind != XP_UI_CANCEL && uiSceneFailed()) {
    requestUpdate();
    return;
  }
  switch (effect.kind) {
    case XP_UI_CANCEL:
      onBackButton();
      break;
    case XP_UI_ACTIVATE:
      if (touchActivated) haptic_feedback::touchAction(false);
      activateIndex(effect.value);
      break;
    case XP_UI_SCROLL:
      LOG_DBG("LIST", "%s swipe delta=%d count=%d", name.c_str(), static_cast<int>(effect.value), listCount());
      break;
    case 4:
      if (longTouch) haptic_feedback::touchAction(true);
      onRowLongPress(effect.value);
      break;
    default:
      break;
  }
}
void SettingsUiActivity::onBackButton() { finish(); }
void SettingsUiActivity::drawFooter() {
  const auto labels = footerLabels();
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}

MappedInputManager::Labels SettingsUiActivity::footerLabels() const {
  return mappedInput.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
}

const char* SettingsUiActivity::text(uint32_t handle) const {
  if (handle == 0 || handle >= 0x80000000u) return nullptr;
  const auto* row = rowAt((handle - 1) / 4);
  if (!row) return nullptr;
  switch ((handle - 1) % 4) {
    case 0:
      return row->label;
    case 1:
      return row->subtitle;
    case 2:
      return row->value;
    default:
      return nullptr;
  }
}

XpUiSettingsResources SettingsUiActivity::resources() {
  return {this,
          [](void* p, uint16_t index, XpUiSettingsRow* out) -> uint8_t {
            const auto* row = static_cast<SettingsUiActivity*>(p)->rowAt(index);
            if (!row || !row->label) return 0;
            *out = {row->label, row->subtitle, row->value, row->icon, row->toggle, row->toggleChecked, row->enabled, 0};
            return 1;
          },
          [](void* p, const char* value, int32_t font, uint8_t bold) -> int32_t {
            return static_cast<SettingsUiActivity*>(p)->renderer.getTextWidth(font, value,
                                                                              static_cast<EpdFontFamily::Style>(bold));
          },
          [](void* p, const char* value, int32_t font, uint8_t bold, uint8_t lines, int16_t width) -> int32_t {
            auto& self = *static_cast<SettingsUiActivity*>(p);
            self.textTarget.setFont(0, font);
            fui::TextStyle style;
            style.font = 0;
            style.bold = bold;
            style.maxLines = lines;
            return fui::measureWrappedText(self.textTarget, value, style, width).height;
          },
          [](void* p, int32_t font) -> int32_t {
            return static_cast<SettingsUiActivity*>(p)->renderer.getLineHeight(font);
          },
          static_cast<uint16_t>(listCount()),
          0};
}

void SettingsUiActivity::render(RenderLock&& lock) {
#if FREEINK_DEVICE_X3 && defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    LOG_ERR("RUI", "Cannot build scene in %s", name.c_str());
    return;
  }
  using Result = SimpleScreenPresentation::Result;
  // Release capture scratch before entering the ordinary header on fallback.
  const auto compare = [&]() __attribute__((noinline)) {
    if (!display.usesBandPath()) return Result::Unavailable;
    struct TextRows {
      XpUiPaint source;
      GfxRenderer& renderer;
      const char* labels[4];
      const char* values[4];

      const char* text(uint32_t id) const {
        const auto slot = (id - 1) % 4;
        if (slot == 0) return labels[(id - 1) / 4];
        if (slot == 2) return values[(id - 1) / 4];
        return nullptr;
      }
    } rows{rustResources(), renderer, {}, {}};
    auto bindings = rows.source;
    // Clock sync synthesizes each lookup in a reusable row. Keep its four
    // label/value pairs with the scene so validation and repaint never touch that scratch.
    if (kind == XP_UI_SETTINGS_SYNC) {
      for (int i = 0; i < 4; ++i) {
        const auto* row = rowAt(i);
        rows.labels[i] = row->label;
        rows.values[i] = row->value;
      }
      bindings.context = &rows;
      bindings.resource_valid = [](void* p, uint32_t id, uint32_t gen) -> uint8_t {
        const auto& r = *static_cast<TextRows*>(p);
        if (id > 0 && id <= 16) return gen == 1 && r.text(id);
        return r.source.resource_valid(r.source.context, id, gen);
      };
      bindings.resource = [](void* p, const XpGlyphTarget* target, const XpUiCommand* c, XpUiRect clip) {
        const auto& r = *static_cast<TextRows*>(p);
        if (c->resource > 0 && c->resource <= 16) {
          r.renderer.drawUiText(*c, clip, r.text(c->resource));
        } else {
          r.source.resource(r.source.context, target, c, clip);
        }
      };
    }

    SimpleScreenPresentation frame(
        renderer, scene, bindings, 0x80000001u, 0x80000002u,
        {this, [](const void* owner) { return static_cast<const SettingsUiActivity*>(owner)->footerLabels(); }});
    if (!frame.prepareHeader(headerTitle(), headerTrailing(), true)) return Result::Unavailable;
    return frame.paintBuffered() ? Result::Painted : Result::Rejected;
  };
  switch (compare()) {
    case Result::Unavailable:
      paintRustScene(scene);
      break;
    case Result::Painted:
      finishPaintedScene(scene, true);
      break;
    case Result::Rejected:
      rejectRustScene();
      LOG_ERR("RUI", "Invalid scene in %s", name.c_str());
      break;
  }
#else
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    UiPlanMetrics metrics(renderer.getFontMap().raw());
    renderBandList([](void* owner, ListBandPresentation& frame, const XpUiCommand& command, XpUiRect clip) {
      auto& self = *static_cast<SettingsUiActivity*>(owner);
      switch (command.resource) {
        case 0x80000001u:
          if (self.kind == XP_UI_SETTINGS_SECTION) frame.popupUnderlay = ListBandPresentation::PopupUnderlay::Settings;
          return frame.screenHeader(command, clip, self.headerTitle(), self.headerTrailing(), true);
        case 0x80000002u:
          return frame.footer(command, clip, self.footerLabels());
        case 0x80000003u:
          return frame.statusPreview(command, clip, StatusBarSettingsActivity::previewCaptionPadding);
        default:
          if (command.kind == XP_UI_BITMAP) {
            return frame.stamp(self.rustResources().resource, owner, command, clip);
          }
          return frame.text(command, clip, self.text(command.resource));
      }
    });
    return;
  }
#endif
  RustActivityAdapter::render(std::move(lock));
#endif
}

bool SettingsUiActivity::buildRustScene(XpUiScene& scene) {
  if ((!commands && !reserveCommands(commandCapacity)) || listCount() < 0 || listCount() > UINT16_MAX) return false;
  prepareRows();
  XpUiListState snapshot{};
  {
    ModelLock lock(*this);
    snapshot = state;
    renderingScroll = state.pending_scroll;
  }
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  const auto device = textTarget.deviceContext();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  auto& layout = building.layout;
  layout = {};
  auto& style = layout.list;
  style.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  style.area = {device.safeArea.left, device.safeArea.top,
                static_cast<int16_t>(device.width - device.safeArea.left - device.safeArea.right),
                static_cast<int16_t>(device.height - device.safeArea.top - device.safeArea.bottom)};
  style.font = fonts.bodyFontId;
  style.row_height = mappedInput.hasTouch() ? 0 : m.listRowHeight;
  style.row_gap = m.listRowGap;
  style.inset = m.listInset;
  style.padding = m.listSidePadding;
  style.scroll_width = m.listScrollWidth;
  style.radius = m.listRowRadius;
  style.selection = m.listSelectionStyle;
  style.scroll_left = m.listScrollSide;
  style.bold = m.listTitleBold;
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.small_font = fonts.smallFontId;
  layout.fixed_font = UI_12_FONT_ID;
  layout.help_font = UI_10_FONT_ID;
  layout.top_padding = m.topPadding;
  layout.header_height = m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.tab_height = m.tabBarHeight;
  layout.preview_height = UITheme::getInstance().getStatusBarHeight();
  layout.side_padding = m.contentSidePadding;
  layout.flags = smallLabelsOnTouch() ? XP_UI_SETTINGS_SMALL_LABELS_ON_TOUCH : 0;
  layout.kind = kind;
  layout.touch = mappedInput.hasTouch();
  const auto services = resources();
  for (;;) {
    const XpUiBuffer buffer{commands.get(), nullptr, commandCapacity, 0};
    const auto result = xp_ui_settings_view(&snapshot, &layout, &services, &buffer, &next, &scene, &building.hits);
    if (result == 1) return true;
    if (result != 2 || !reserveCommands(commandCapacity + 16)) return false;
  }
}
void SettingsUiActivity::rustPublished() {
  xp_ui_settings_list_publish(&state, &next, renderingScroll);
  publishedHits = building.hits;
}
XpUiPaint SettingsUiActivity::rustResources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t handle, uint32_t generation) -> uint8_t {
            if (generation != 1) return false;
            if (handle >= 0x80000001u && handle <= 0x80000003u) return true;
            const auto& self = *static_cast<SettingsUiActivity*>(p);
            if (handle > 0 && handle < 0x80000000u && (handle - 1) % 4 == 3) {
              const auto* row = self.rowAt((handle - 1) / 4);
              return row && row->icon > 0 && row->icon <= 6;
            }
            return self.text(handle) != nullptr;
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
            auto& self = *static_cast<SettingsUiActivity*>(p);
            const auto r = command->rect;
            switch (command->resource) {
              case 0x80000001u:
                GUI.drawHeader(self.renderer, Rect{r.x, r.y, r.w, r.h}, self.headerTitle(), self.headerTrailing());
                return;
              case 0x80000002u:
                self.drawFooter();
                return;
              case 0x80000003u:
                self.drawPreview();
                return;
            }
            if (command->kind == XP_UI_BITMAP) {
              static constexpr const freeink::Icon* icons[] = {&icon_settings_32,  &icon_smartphone_32,
                                                               &icon_book_open_32, &icon_pointer_32,
                                                               &icon_library_32,   &icon_wifi_32};
              const auto* row = self.rowAt((command->resource - 1) / 4);
              const auto old = self.renderer.getClipRect();
              self.renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
              self.textTarget.bitmap({r.x, r.y, r.w, r.h}, fui::bitmapFromIcon(*icons[row->icon - 1]),
                                     fui::BitmapMode::Contain,
                                     fui::Paint::solid(command->paint == 1 ? fui::Color::White : fui::Color::Black));
              self.renderer.setClipRect(old[0], old[1], old[2], old[3]);
            } else
              self.renderer.drawUiText(*command, clip, self.text(command->resource));
          }};
}

bool SettingsUiActivity::rustSceneCurrent() const { return state.navigation_revision == next.navigation_revision; }
