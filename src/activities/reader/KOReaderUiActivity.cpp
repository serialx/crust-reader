#include "KOReaderUiActivity.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "KOReaderSyncActivity.h"
#include "components/KOReaderBands.h"
#endif

#include <I18n.h>
#include <Memory.h>

#include <algorithm>
#include <cstddef>

#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

static_assert(sizeof(XpKoState) == 12 && sizeof(XpKoOptions) == 12);
static_assert(offsetof(XpKoOptions, local_percentage) == 0 && offsetof(XpKoOptions, smart) == 4);

KOReaderUiActivity::KOReaderUiActivity(const char* name, GfxRenderer& renderer, MappedInputManager& input,
                                       XpKoKind kind)
    : RustActivityAdapter(name, renderer, input) {
  xp_ui_koreader_init(&model, kind, 0, 0);
}
bool KOReaderUiActivity::initializeUi() {
  const unsigned count = model.kind == XP_KO_SYNC ? 32 : 6;
  commands = makeUniqueNoThrow<XpUiCommand[]>(count);
  if (!commands) {
    LOG_ERR("RUI", "Cannot allocate %u command bytes", count * unsigned(sizeof(XpUiCommand)));
    return false;
  }
  refreshSharedUiThemeTokens(renderer.getLineHeight(uiScaleSpec().bodyFontId));
  return true;
}
void KOReaderUiActivity::onExit() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
#endif
  publication.ready = false;
  commands.reset();
  Activity::onExit();
}
bool KOReaderUiActivity::preventAutoSleep() {
  ModelLock lock(*this);
  return xp_ui_koreader_busy(&model);
}
void KOReaderUiActivity::publish(XpKoPhase phase, XpKoMessage message, uint8_t selected, const char* error) {
  const char* text = nullptr;
  switch (message) {
    case XP_KO_NO_MESSAGE:
      if (phase == XP_KO_FAILED) text = "";
      break;
    case XP_KO_HASH:
      text = tr(STR_CALC_HASH);
      break;
    case XP_KO_HASH_FAILED:
      text = tr(STR_HASH_FAILED);
      break;
    case XP_KO_CLIPPINGS:
      text = tr(STR_SYNCING_CLIPPINGS);
      break;
    case XP_KO_CLIPPINGS_FAILED:
      text = tr(STR_CLIPPING_SYNC_FAILED);
      break;
    case XP_KO_FETCH:
      text = tr(STR_FETCH_PROGRESS);
      break;
    case XP_KO_UPLOAD:
      text = tr(STR_UPLOAD_PROGRESS);
      break;
    case XP_KO_SAVE_FAILED:
      text = tr(STR_SAVE_PROGRESS_FAILED);
      break;
    case XP_KO_WIFI_FAILED:
      text = tr(STR_WIFI_CONN_FAILED);
      break;
    case XP_KO_AUTH_BUSY:
      text = model.kind == XP_KO_SIGNUP ? tr(STR_CREATING_ACCOUNT) : tr(STR_AUTHENTICATING);
      break;
    case XP_KO_AUTH_OK:
      text = model.kind == XP_KO_SIGNUP ? tr(STR_ACCOUNT_CREATED) : tr(STR_AUTH_SUCCESS);
      break;
    case XP_KO_USER_EXISTS:
      text = tr(STR_USERNAME_TAKEN);
      break;
    case XP_KO_SERVICE_ERROR:
      text = error ? error : "";
      break;
  }
  ModelLock lock(*this);
  xp_ui_koreader_publish(&model, phase, selected);
  if (text) status = text;
}
void KOReaderUiActivity::markReturn() {
  ModelLock lock(*this);
  xp_ui_koreader_mark_return(&model, millis());
}
const char* KOReaderUiActivity::resourceText(uint32_t handle) const { return handle == 3 ? paintedStatus : nullptr; }
XpUiInterest KOReaderUiActivity::rustInterest(uint32_t now) const { return xp_ui_koreader_interest(&model, now); }
void KOReaderUiActivity::rustSceneFailed() {
  model.touch_armed = 0;
  touchDispatched = false;
}
XpUiEffect KOReaderUiActivity::updateRust(const XpUiInput& input) {
  auto effect = xp_ui_koreader_update(&model, &input);
  touchDispatched = input.action && (input.touch_flags & XP_UI_TOUCH_RELEASED) && effect.kind == XP_UI_ACTIVATE;
  // The original touch router invalidates after the synchronous handler.
  if (touchDispatched) effect.invalidate = 0;
  return effect;
}
void KOReaderUiActivity::sampleLayout(XpKoLayout& layout) const {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto& tokens = refreshSharedUiThemeTokens(renderer.getLineHeight(uiScaleSpec().bodyFontId));
  int top = 0, right = 0, bottom = 0, left = 0;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto header = painting.kind == XP_KO_SYNC ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                                                  : Rect{0, m.topPadding, renderer.getScreenWidth(), m.headerHeight};
  const auto fonts = uiScaleSpec();
  auto& style = layout.list;
  style.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  style.area = {static_cast<int16_t>(left), static_cast<int16_t>(top),
                static_cast<int16_t>(style.screen.w - left - right),
                static_cast<int16_t>(style.screen.h - top - bottom)};
  style.font = fonts.bodyFontId;
  style.min_touch = std::max(freeink::ui::DeviceContext{}.minTouchSize, tokens.minTouchSize);
  style.row_height = mappedInput.hasTouch() ? tokens.rowHeight : m.listRowHeight;
  style.row_gap = tokens.listRowGap;
  style.inset = tokens.listInset;
  style.padding = tokens.listSidePadding;
  style.radius = tokens.listRowRadius;
  style.selection = static_cast<uint8_t>(tokens.listSelectionStyle);
  style.bold = tokens.bodyText.bold;
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.header = {static_cast<int16_t>(header.x), static_cast<int16_t>(header.y), static_cast<int16_t>(header.width),
                   static_cast<int16_t>(header.height)};
  layout.small_font = fonts.smallFontId;
  layout.fixed_font = UI_10_FONT_ID;
  layout.header_bottom = m.topPadding + m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.space_xs = tokens.spaceXs;
  layout.space_sm = tokens.spaceSm;
  layout.space_md = tokens.spaceMd;
  layout.space_lg = tokens.spaceLg;
  layout.body_height = renderer.getLineHeight(fonts.bodyFontId);
  layout.small_height = renderer.getLineHeight(fonts.smallFontId);
  layout.fixed_height = renderer.getLineHeight(UI_10_FONT_ID);
  layout.touch = mappedInput.hasTouch();
  const auto* deviceText = resourceText(6);
  layout.has_device = deviceText && deviceText[0];
}

XpKoView KOReaderUiActivity::viewResources() {
  return {this,
          [](void* p, uint32_t id) { return static_cast<KOReaderUiActivity*>(p)->resourceText(id); },
          [](void* p, const XpUiScene* scene) { static_cast<KOReaderUiActivity*>(p)->publishRustScene(*scene); },
          {icon_download_24_bits, icon_upload_24_bits},
          nullptr,
          static_cast<uint8_t>(I18N.getLanguage())};
}

void KOReaderUiActivity::render(RenderLock&&) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
  UiPlanMetrics metrics(display.usesBandPath() ? renderer.getFontMap().raw() : nullptr);
#endif
  {
    ModelLock lock(*this);
    painting = model;
    paintedStatus = status;
    snapshotResources();
  }
  prepareText();
  if (!commands && !initializeUi()) {
    rejectRustScene();
    return;
  }
  XpKoLayout layout{};
  sampleLayout(layout);
  XpUiBuffer buffer{commands.get(), hitBuffers[nextHits], static_cast<uint16_t>(painting.kind == XP_KO_SYNC ? 32 : 6),
                    2};
  XpUiScene scene{};
  auto view = viewResources();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  static_assert(sizeof(ListBandPresentation::Receipt) <= sizeof(hitBuffers));
  KOReaderBands bands{{this, replay}, buffer.command_capacity, hitBuffers};
  if (display.usesBandPath()) view.bands = &bands;
#endif
  if (!xp_ui_koreader_view(&painting, &layout, &buffer, &scene, &view)) rejectRustScene();
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool KOReaderUiActivity::replay(void* p, PresentationSource::Use use, void* context, DetachedRows* rows, bool repeat) {
  auto& self = *static_cast<KOReaderUiActivity*>(p);
  const auto* source = self.renderer.presentationSource();
  if (!source || source->owner != p || source->replay != replay) return false;
  const auto& receipt = *reinterpret_cast<const ListBandPresentation::Receipt*>(source);
  const uint16_t count = self.painting.kind == XP_KO_SYNC ? 32 : 6;
  if (!receipt.commands || receipt.commands > count) return false;
  auto* sync = self.painting.kind == XP_KO_SYNC && self.painting.phase == XP_KO_RESULT
                   ? static_cast<KOReaderSyncActivity*>(&self)
                   : nullptr;
  if (sync && !sync->restoreChapterLabel()) return false;
  UiPlanMetrics metrics(repeat && rows ? nullptr : self.renderer.getFontMap().raw());
  KOReaderBands bands{{p, replay}, count, nullptr, &receipt, use, context, rows, repeat};
  auto view = self.viewResources();
  view.bands = &bands;
  XpUiScene scene{self.commands.get(), nullptr, nullptr, 1, receipt.commands, 0, 0, XP_UI_NONE, 0};
  const bool ready = xp_ui_koreader_view(nullptr, nullptr, nullptr, &scene, &view);
  if (sync) std::string().swap(sync->remoteChapter);
  return ready;
}
#endif

void KOReaderUiActivity::applyRustEffect(const XpUiEffect& effect) {
  const bool blocked =
      rustSceneRejected() && effect.kind == XP_UI_ACTIVATE && !(model.kind != XP_KO_SYNC && effect.value == 3);
  if (blocked) {
    requestUpdate();
    return;
  }
  performEffect(effect);
  if (touchDispatched) requestUpdate();
  XpUiEffect pending{};
  {
    ModelLock lock(*this);
    if (model.pending_back) {
      const XpUiInput empty{};
      pending = xp_ui_koreader_update(&model, &empty);
    }
  }
  if (pending.kind) performEffect(pending);
}

void KOReaderUiActivity::cancelRejectedInput(const XpUiInput& input) {
  XpUiInput back{};
  back.pressed = input.pressed & XP_UI_BACK;
  back.released = input.released & XP_UI_BACK;
  back.now_ms = input.now_ms;
  XpUiEffect effect{};
  {
    ModelLock lock(*this);
    effect = updateRust(back);
  }
  applyRustEffect(effect);
}

bool KOReaderUiActivity::rustSceneCurrent() const {
  return model.kind == painting.kind && model.phase == painting.phase;
}
