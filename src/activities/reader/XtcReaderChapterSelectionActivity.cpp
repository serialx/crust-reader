#include "XtcReaderChapterSelectionActivity.h"

#include <BoardConfig.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_simple_screen.h>

#include <cstring>

#include "CrossPointSettings.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/themes/BaseTheme.h"
#include "fontIds.h"

XtcReaderChapterSelectionActivity::XtcReaderChapterSelectionActivity(GfxRenderer& renderer,
                                                                     MappedInputManager& mappedInput,
                                                                     const std::shared_ptr<Xtc>& xtc,
                                                                     const uint32_t currentPage)
    : RustActivityAdapter("XtcReaderChapterSelection", renderer, mappedInput), xtc(xtc), currentPage(currentPage) {}

const char* XtcReaderChapterSelectionActivity::text(const uint32_t handle) const {
  switch (handle) {
    case XP_UI_XTC_TITLE:
      return tr(STR_SELECT_CHAPTER);
    case XP_UI_XTC_EMPTY:
      return tr(STR_NO_CHAPTERS);
    default:
      if (handle >= XP_UI_XTC_FOOTER && handle < XP_UI_XTC_FOOTER + 4)
        return arena ? arena->hints[handle - XP_UI_XTC_FOOTER] : nullptr;
      if (xtc && handle > 0 && handle <= xtc->getChapters().size()) {
        const auto& chapter = xtc->getChapters()[handle - 1];
        return chapter.name_len == 0 ? tr(STR_UNNAMED) : reinterpret_cast<const char*>(chapter.name);
      }
      return nullptr;
  }
}

XpUiResources XtcReaderChapterSelectionActivity::resources() {
  return {this,
          [](void* p, uint32_t handle, uint16_t* length) -> const uint8_t* {
            const char* value = static_cast<XtcReaderChapterSelectionActivity*>(p)->text(handle);
            const size_t size = value ? strlen(value) : 0;
            *length = size < XP_UI_MAX_TEXT ? static_cast<uint16_t>(size) : 0;
            return size < XP_UI_MAX_TEXT ? reinterpret_cast<const uint8_t*>(value) : nullptr;
          },
          [](void* p, uint16_t index, uint32_t* start, uint32_t* end) {
            const auto& book = static_cast<XtcReaderChapterSelectionActivity*>(p)->xtc;
            const auto& chapter = book->getChapters()[index];
            *start = chapter.start_page;
            *end = chapter.end_page;
          },
          static_cast<uint16_t>(xtc ? xtc->getChapters().size() : 0),
          static_cast<uint8_t>(!!xtc),
          0,
          1};
}

void XtcReaderChapterSelectionActivity::onEnter() {
  Activity::onEnter();
  publication.ready = false;
  arena = makeUniqueNoThrow<Arena>();
  if (!arena || (xtc && xtc->getChapters().size() > UINT16_MAX)) {
    LOG_ERR("RUI", "Cannot allocate chapter scene");
    applyRustEffect(XpUiEffect{0, XP_UI_CANCEL, 0, {0, 0}});
    return;
  }
  const auto labels = mappedInput.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
  arena->hints[0] = labels.btn1;
  arena->hints[1] = labels.btn2;
  arena->hints[2] = labels.btn3;
  arena->hints[3] = labels.btn4;
  const auto book = resources();
  xp_ui_list_init(&state, &book, currentPage);
  requestUpdate();
}

void XtcReaderChapterSelectionActivity::onExit() {
  publication.ready = false;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
#endif
  arena.reset();
  Activity::onExit();
}

XpUiPaint XtcReaderChapterSelectionActivity::rustResources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t handle, uint32_t generation) -> uint8_t {
            const char* value = static_cast<XtcReaderChapterSelectionActivity*>(p)->text(handle);
            return generation == 1 && value && strlen(value) < XP_UI_MAX_TEXT;
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
            const auto& self = *static_cast<XtcReaderChapterSelectionActivity*>(p);
            const char* value = self.text(command->resource);
            if (command->kind == XP_UI_HINT_TEXT) {
              const auto old = self.renderer.getClipRect();
              self.renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
              BaseTheme::drawHintLabel(self.renderer, command->font, value, command->rect.x, command->rect.w,
                                       command->rect.y, command->rect.h);
              self.renderer.setClipRect(old[0], old[1], old[2], old[3]);
            } else {
              self.renderer.drawUiText(*command, clip, value);
            }
          }};
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
void XtcReaderChapterSelectionActivity::render(RenderLock&& lock) {
  // Publish a rejected scene's retry at the same point as the buffered renderer.
  if (!display.usesBandPath() || rustSceneRejected()) {
    RustActivityAdapter::render(std::move(lock));
    return;
  }
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  XpChapterCuts cuts{};
  cuts.stride = 1;
  const auto* current = renderer.presentationSource();
  if (metrics.active() && current && current->owner == this && current->replay == replay && arena) {
    const auto& receipt = *reinterpret_cast<const ListBandPresentation::Receipt*>(current);
    const auto& clear = arena->commands[0];
    cuts.generation = clear.text_start | (uint32_t(clear.text_len) << 16);
    // Nonempty chapter names are immutable while the XTC owns the arena.
    for (unsigned i = 1; i < receipt.commands; ++i) {
      const auto& c = arena->commands[i];
      if (!c.text_len || c.kind != XP_UI_TEXT_HANDLE || c.max_lines != 1 || c.align || c.resource >= XP_UI_XTC_TITLE)
        continue;
      if (!cuts.first) {
        cuts.first = c.resource;
        cuts.font = c.font;
        cuts.width = c.rect.w;
        cuts.style = c.style;
      }
      if (c.font == cuts.font && c.style == cuts.style && c.rect.w == cuts.width &&
          c.resource - cuts.first < std::size(cuts.lengths))
        cuts.lengths[c.resource - cuts.first] = c.text_len;
    }
  }
  forgetListPresentation();
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    return;
  }
  // tryBandList publishes the new hit bank before writing the receipt into the inactive one.
  static_assert(sizeof(ListBandPresentation::Receipt) <= sizeof(arena->hits[0]));
  static_assert(alignof(ListBandPresentation::Receipt) <= alignof(XpUiInteraction));
  auto* receipt = reinterpret_cast<ListBandPresentation::Receipt*>(arena->hits[buildHits ^ 1]);
  if (metrics.active()) {
    for (unsigned i = 1; i < scene.command_count; ++i) {
      const auto& c = scene.commands[i];
      if (c.kind != XP_UI_TEXT_HANDLE || c.resource >= XP_UI_XTC_TITLE) continue;
      if (cuts.first != c.resource) {
        cuts.first = c.resource;
        cuts.generation = 0;
      }
      break;
    }
  }
  if (!tryBandList(scene, freeze, receipt, replay, WindowScreen::None, nullptr, metrics.active() ? &cuts : nullptr)) {
    paintRustScene(scene);
    return;
  }
  if (!metrics.active() || !cuts.generation || !xtc) return;
  auto& clear = arena->commands[0];
  clear.text_start = uint16_t(cuts.generation);
  clear.text_len = uint16_t(cuts.generation >> 16);
  for (unsigned i = 1; i < scene.command_count; ++i) {
    auto& c = arena->commands[i];
    if (c.kind == XP_UI_TEXT_HANDLE && c.max_lines == 1 && !c.align && c.font == cuts.font && c.style == cuts.style &&
        c.rect.w == cuts.width && c.resource - cuts.first < std::size(cuts.lengths) && c.resource &&
        c.resource <= xtc->getChapters().size() && xtc->getChapters()[c.resource - 1].name_len)
      c.text_len = cuts.lengths[c.resource - cuts.first];
  }
}

bool XtcReaderChapterSelectionActivity::freeze(void* ctx, ListBandPresentation& frame, const XpUiCommand& command,
                                               XpUiRect clip) {
  auto& owner = *static_cast<XtcReaderChapterSelectionActivity*>(ctx);
  if (frame.chapterCuts && command.kind == XP_UI_TEXT_HANDLE && command.resource < XP_UI_XTC_TITLE)
    return frame.text(command, clip, owner.text(command.resource));
  return frame.stamp(owner.rustResources().resource, ctx, command, clip);
}

bool XtcReaderChapterSelectionActivity::replay(void* ctx, PresentationSource::Use use, void* data,
                                               DetachedRows* detached, bool repeat) {
  auto& self = *static_cast<XtcReaderChapterSelectionActivity*>(ctx);
  const auto* current = self.renderer.presentationSource();
  if (!current || current->owner != ctx || !self.arena) return false;
  const auto& receipt = *reinterpret_cast<const ListBandPresentation::Receipt*>(current);
  if (receipt.commands > std::size(self.arena->commands)) return false;
  if (detached && repeat) {
    auto commands = makeUniqueNoThrow<XpUiCommand[]>(receipt.commands);
    if (!commands) return false;
    std::copy_n(self.arena->commands, receipt.commands, commands.get());
    for (unsigned i = 0; i < receipt.commands; ++i)
      if (commands[i].kind == XP_UI_HINT_TEXT) commands[i].kind = XP_UI_TEXT_HANDLE;
    const auto describe = [](void* p, const XpUiCommand& c, SleepListLeaf& leaf) {
      const auto& self = *static_cast<XtcReaderChapterSelectionActivity*>(p);
      leaf.labels[0] = self.text(c.resource);
      if (c.resource >= XP_UI_XTC_FOOTER && c.resource < XP_UI_XTC_FOOTER + 4) {
        leaf.kind = SleepListLeaf::Kind::Custom;
        leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& leaf) {
          struct Hint {
            GfxRenderer& renderer;
            const char* label;
          } hint{renderer, leaf.labels[0]};
          return frame.stamp(
              [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
                const auto& hint = *static_cast<Hint*>(p);
                const auto old = hint.renderer.getClipRect();
                hint.renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
                BaseTheme::drawHintLabel(hint.renderer, c->font, hint.label, c->rect.x, c->rect.w, c->rect.y,
                                         c->rect.h);
                hint.renderer.setClipRect(old[0], old[1], old[2], old[3]);
              },
              &hint, c, clip);
        };
      }
      return leaf.labels[0] != nullptr;
    };
    if (captureSleepList(self.renderer, commands.get(), receipt.commands, receipt, ctx, describe, *detached))
      return true;
  }
  XpUiBuffer buffer{self.arena->commands, nullptr, static_cast<uint16_t>(std::size(self.arena->commands)), 0};
  UiPlanMetrics metrics(self.renderer.getFontMap().raw());
  return self.replayList(buffer, receipt, freeze, use, data, detached);
}
#endif

bool XtcReaderChapterSelectionActivity::buildRustScene(XpUiScene& scene) {
  if (!arena) return false;
  const auto& metrics = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto scale = uiScaleSpec();
  const bool touch = BoardConfig::hasTouch();
  XpUiXtcLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.list.screen = layout.screen;
  layout.list.font = scale.bodyFontId;
  layout.list.row_height = touch ? 0 : metrics.listRowHeight;
  layout.list.row_gap = metrics.listRowGap;
  layout.list.inset = metrics.listInset;
  layout.list.padding = metrics.listSidePadding;
  layout.list.scroll_width = metrics.listScrollWidth;
  layout.list.radius = metrics.listRowRadius;
  layout.list.selection = metrics.listSelectionStyle;
  layout.list.scroll_left = metrics.listScrollSide;
  layout.list.bold = metrics.listTitleBold;
  layout.title_font = UI_12_FONT_ID;
  layout.hint_font = SETTINGS.uiTheme == CrossPointSettings::CLASSIC ? UI_10_FONT_ID : SMALL_FONT_ID;
  layout.top_padding = metrics.topPadding;
  layout.header_height = metrics.headerHeight;
  layout.spacing = metrics.verticalSpacing;
  switch (static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme)) {
    case CrossPointSettings::CLASSIC:
      layout.footer_style = 0;
      break;
    case CrossPointSettings::ROUNDEDRAFF:
      layout.footer_style = 2;
      break;
    case CrossPointSettings::LYRA:
    case CrossPointSettings::LYRA_3_COVERS:
    case CrossPointSettings::COVER_GRID:
      layout.footer_style = 1;
      break;
  }
  layout.touch = touch;
  const auto book = resources();
  const auto fonts = rustMetrics();
  XpUiListState snapshot{};
  {
    ModelLock lock(*this);
    snapshot = state;
    renderingScroll = snapshot.pending_scroll;
  }
  const XpUiBuffer buffer{arena->commands, arena->hits[buildHits], 78, 32};
  return xp_ui_xtc_view(&snapshot, &layout, &fonts, &book, &buffer, &arena->nextState, &scene) != 0;
}

void XtcReaderChapterSelectionActivity::rustPublished() {
  xp_ui_list_publish(&state, &arena->nextState, renderingScroll);
  buildHits ^= 1;
}

XpUiEffect XtcReaderChapterSelectionActivity::updateRust(const XpUiInput& input) {
  return xp_ui_list_update(&state, &input, xtc ? xtc->getChapters().size() : 0, !!xtc);
}

void XtcReaderChapterSelectionActivity::applyRustEffect(const XpUiEffect& effect) {
  switch (static_cast<XpUiEffectKind>(effect.kind)) {
    case XP_UI_CANCEL: {
      ActivityResult result;
      result.isCancelled = true;
      setResult(std::move(result));
      finish();
      break;
    }
    case XP_UI_ACTIVATE:
      if (xtc && effect.value >= 0 && static_cast<size_t>(effect.value) < xtc->getChapters().size()) {
        setResult(PageResult{xtc->getChapters()[effect.value].start_page});
        finish();
      }
      break;
    case XP_UI_SCROLL:
      LOG_DBG("LIST", "%s swipe delta=%d count=%d", name.c_str(), static_cast<int>(effect.value),
              xtc ? static_cast<int>(xtc->getChapters().size()) : 0);
      break;
    case XP_UI_EFFECT_NONE:
      break;
  }
}
