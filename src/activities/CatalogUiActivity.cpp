#include "CatalogUiActivity.h"

#include <Memory.h>

#include <algorithm>
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PreparedUiLabel.h>
#include <esp_memory_utils.h>
#endif

#include "components/CatalogScreens.h"
#include "components/UiAppHelpers.h"
#include "components/icons/headerIcons.h"
#include "components/icons/opdsIcons.h"
#include "components/icons/search32.h"
#include "fontIds.h"
#include "util/QrUtils.h"
static_assert(sizeof(XpUiCatalogState) == 84);
static_assert(offsetof(XpUiCatalogState, mode) == 61);
static_assert(sizeof(XpUiCatalogHits) == 288);
static_assert(offsetof(XpUiCatalogHits, controls) == 140);
static_assert(sizeof(XpUiCatalogLayout) == 108);
static_assert(offsetof(XpUiCatalogLayout, search_button) == 48);
static_assert(sizeof(XpUiCatalogRow) == 4 * sizeof(void*));
static_assert(offsetof(XpUiCatalogResources, count) == 6 * sizeof(void*));
namespace fui = freeink::ui;
CatalogUiActivity::CatalogUiActivity(const char* name, GfxRenderer& renderer, MappedInputManager& input,
                                     XpUiCatalogKind kind, int index, bool picker)
    : RustActivityAdapter(name, renderer, input), target(makeUiTarget(renderer)) {
  xp_ui_catalog_init(&ui, kind, index, picker);
}
CatalogUiActivity::~CatalogUiActivity() { vSemaphoreDelete(resourceMutex); }
bool CatalogUiActivity::reserveCommands(uint16_t count) {
  if (commands && count <= capacity) return true;
  if (count > 128) return false;
  commands.reset();
  capacity = count;
  commands = makeUniqueNoThrow<XpUiCommand[]>(count);
  if (!commands) {
    LOG_ERR("RUI", "Cannot allocate %u command bytes", unsigned(count * sizeof(XpUiCommand)));
    return false;
  }
  capacity = count;
  return true;
}
void CatalogUiActivity::onEnter() {
  Activity::onEnter();
  publication.ready = false;
  resetSelection();
  if (!reserveCommands(ui.kind == XP_UI_CATALOG_HUB ? 16 : ui.kind >= XP_UI_CATALOG_BROWSER ? 48 : 32)) {
    onBackButton();
    return;
  }
  requestUpdate();
}
void CatalogUiActivity::onExit() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
  overflowLabels.reset();
#endif
  publication.ready = false;
  commands.reset();
  capacity = 0;
  Activity::onExit();
}
void CatalogUiActivity::loop() {
  if (handleCustomInput()) return;
  if (consumeRejectedInput()) return;
  int x = 0, y = 0;
  bool listOwnsTouch;
  {
    ModelLock lock(*this);
    listOwnsTouch = ui.kind == XP_UI_CATALOG_PLUGINS && !ui.popup &&
                    (ui.mode == XP_UI_CATALOG_PLUGIN_PICKER || ui.mode == XP_UI_CATALOG_LIST_PICKER ||
                     ui.mode == XP_UI_CATALOG_BROWSING);
  }
  if (listOwnsTouch && mappedInput.wasScreenLongPress(x, y)) {
    XpUiInput input{};
    input.touch_flags = XP_UI_TOUCH_RELEASED;
    input.touch_x = x;
    input.touch_y = y;
    input.action = XP_UI_CATALOG_UNINSTALL;
    XpUiEffect effect;
    {
      ModelLock lock(*this);
      effect = updateRust(input);
    }
    if (effect.invalidate) requestUpdate();
    applyRustEffect(effect);
    return;
  }
  RustActivityAdapter::loop();
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
void CatalogUiActivity::stageCatalogHits(const XpUiCatalogHits& hits) {
  ModelLock lock(*this);
  publication.ready = false;
  publishedHits = hits;
}

bool CatalogUiActivity::captureCatalogLabels(const XpUiScene& scene, const char** labels) {
  new (&presented) Presented{};
  presented.baseCommands = scene.command_count;
  presented.footer = footerLabels();
  presented.search =
      paintState.kind >= XP_UI_CATALOG_BROWSER && paintState.mode == XP_UI_CATALOG_BROWSING && hasSearch();
  presented.saveError = paintState.kind == XP_UI_CATALOG_EDITOR && paintState.save_error;
  size_t extraBytes = 0;
  auto capture = [&](char* extra, size_t extraCapacity) {
    char* layoutText = presentedLayout;
    size_t layoutBytes = sizeof(presentedLayout);
    char* small = presented.strings;
    size_t available = sizeof(presented.strings);
    char* tail = reinterpret_cast<char*>(commands.get() + scene.command_count);
    size_t tailBytes = (capacity - scene.command_count) * sizeof(XpUiCommand);
    unsigned resolved = 0;
    extraBytes = 0;
    auto copy = [&](const char* value, const char*& slot, const XpUiCommand* command = nullptr) {
      if (!value) return false;
      slot = value;
      if (esp_ptr_in_drom(value)) return true;
      for (unsigned i = 0; i < resolved; ++i)
        if (labels[i] && strcmp(value, labels[i]) == 0) {
          slot = labels[i];
          return true;
        }
      size_t bytes = strlen(value) + 1;
      PreparedUiLabel visible;
      if (command && command->max_lines == 1 && bytes > std::max({available, layoutBytes, tailBytes})) {
        if (!visible.prepare(renderer, *command, value)) return false;
        value = visible.singleLine();
        bytes = strlen(value) + 1;
      }
      char* dst;
      if (bytes <= available) {
        dst = small;
        small += bytes;
        available -= bytes;
      } else if (bytes <= layoutBytes) {
        dst = layoutText;
        layoutText += bytes;
        layoutBytes -= bytes;
      } else if (bytes <= tailBytes) {
        dst = tail;
        tail += bytes;
        tailBytes -= bytes;
      } else {
        if (bytes > SIZE_MAX - extraBytes) return false;
        if (!extra) {
          extraBytes += bytes;
          slot = nullptr;
          return true;
        }
        if (bytes > extraCapacity - extraBytes) return false;
        dst = extra + extraBytes;
        extraBytes += bytes;
      }
      memcpy(dst, value, bytes);
      slot = dst;
      return true;
    };
    if (!copy(headerTitle(), presented.title)) return false;
    for (unsigned i = 0; i < scene.command_count; ++i) {
      resolved = i;
      labels[i] = nullptr;
      const auto& c = scene.commands[i];
      if (c.kind == XP_UI_TEXT_HANDLE && !copy(text(c.resource), labels[i], &c)) return false;
      if (c.resource == 0x80000017 && !copy(catalogText(0x80000014), presented.qr)) return false;
    }
    return true;
  };
  if (!capture(nullptr, 0)) return false;
  if (!extraBytes) return true;
  // Only labels exceeding the retired hit, layout and command-tail storage need a visit-owned copy.
  overflowLabels = makeUniqueNoThrow<char[]>(extraBytes);
  return overflowLabels && capture(overflowLabels.get(), extraBytes);
}

bool CatalogUiActivity::describe(void* p, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& self = *static_cast<CatalogUiActivity*>(p);
  const auto& saved = self.presented;
  if (c.kind == XP_UI_TEXT_HANDLE) {
    leaf.labels[0] = reinterpret_cast<const char*>(c.resource);
    return leaf.labels[0] != nullptr;
  }
  switch (c.resource) {
    case 0x80000001:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.labels[0] = saved.title;
      leaf.back = saved.search;
      leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& l) {
        return frame.screenHeader(c, clip, l.labels[0], nullptr, true, l.back ? &icon_search_32 : nullptr);
      };
      return true;
    case 0x8000001c: {
      const auto footer = self.CatalogUiActivity::footerLabels();
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = footer.btn1;
      leaf.labels[1] = footer.btn2;
      leaf.labels[2] = footer.btn3;
      leaf.labels[3] = footer.btn4;
      return true;
    }
    case 0x80000002: {
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = saved.footer.btn1;
      leaf.labels[1] = saved.footer.btn2;
      leaf.labels[2] = saved.footer.btn3;
      leaf.labels[3] = saved.footer.btn4;
      if (saved.saveError) {
        leaf.kind = SleepListLeaf::Kind::Custom;
        leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& l) {
          struct Footer {
            GfxRenderer& renderer;
            const SleepListLeaf& leaf;
          } footer{renderer, l};
          return frame.stamp(
              [](void* raw, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
                auto& f = *static_cast<Footer*>(raw);
                const auto& s = f.leaf.labels;
                GUI.drawButtonHints(f.renderer, s[0], s[1], s[2], s[3]);
                const char* label = tr(STR_ERROR_GENERAL_FAILURE);
                BaseTheme::paintPopup(f.renderer, label, BaseTheme::popupBounds(f.renderer, label));
              },
              &footer, c, clip);
        };
      }
      return true;
    }
    case 0x80000010:
    case 0x80000011:
    case 0x80000012:
    case 0x80000013: {
      static constexpr const freeink::Icon* icons[] = {&icon_page_first_32, &icon_page_prev_32, &icon_page_next_32,
                                                       &icon_page_last_32};
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = fui::bitmapFromIcon(*icons[c.resource - 0x80000010]);
      return true;
    }
    case 0x80000017:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.labels[0] = saved.qr;
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& l) {
        return QrUtils::freezeForReplay(frame, renderer, reinterpret_cast<const uint8_t*>(l.labels[0]),
                                        strlen(l.labels[0]), c, clip);
      };
      return leaf.labels[0] != nullptr;
    default:
      return false;
  }
}
struct CatalogUiActivity::PopupScene {
  XpUiCatalogLayout layout{};
  XpUiCatalogHits hits{};
  XpUiListState next{};
  std::unique_ptr<XpUiCommand[]> commands;
  XpUiScene scene{};
};

bool CatalogUiActivity::buildPopupScene(PopupScene& popup, const XpUiCatalogState& state) {
  // The hub prompt emits the footer, card, title and three buttons.
  constexpr uint16_t modalCapacity = 24;
  const unsigned base = presented.baseCommands;
  popup.commands = makeUniqueNoThrow<XpUiCommand[]>(base + modalCapacity);
  if (!popup.commands) return false;
  std::copy_n(commands.get(), base, popup.commands.get());
  fillCatalogLayout(popup.layout);
  const auto resources = catalogResources();
  XpUiCommand* modal = popup.commands.get() + base;
  const XpUiBuffer buffer{modal, nullptr, modalCapacity, 0};
  if (xp_ui_catalog_view(&state, &popup.layout, &resources, &buffer, &popup.next, &popup.scene, &popup.hits) != 1)
    return false;
  for (unsigned i = 0; i < popup.scene.command_count; ++i) {
    if (modal[i].kind == XP_UI_TEXT_HANDLE) {
      const auto* value = catalogText(modal[i].resource);
      if (!value || !esp_ptr_in_drom(value)) return false;
      modal[i].resource = reinterpret_cast<uint32_t>(value);
    } else if (modal[i].resource == 0x80000002) {
      modal[i].resource = 0x8000001c;
    }
  }
  popup.scene.commands = popup.commands.get();
  popup.scene.command_count += base;
  return true;
}

bool CatalogUiActivity::renderCatalogPopup() {
  const auto* source = renderer.presentationSource();
  if (!source || source->owner != this || source->replay != replay) return false;
  std::unique_ptr<PopupScene> popup;
  std::unique_ptr<ListBandPresentation> frame;
  ListBandPresentation::Receipt commit{};
  uint8_t selection;
  {
    ResourceLock lock(*this);
    {
      ModelLock model(*this);
      if (!ui.popup) return false;
      paintState = ui;
    }
    selection = paintState.popup;
    popup = makeUniqueNoThrow<PopupScene>();
    if (!popup || !buildPopupScene(*popup, paintState)) return false;
    frame = makeUniqueNoThrow<ListBandPresentation>(renderer, popup->scene);
    if (!frame) return false;
    commit.source = {this, replay};
    commit.commands = popup->scene.command_count;
    commit.status = presented.receipt.status;
    frame->record(commit);
    const XpUiPaint paint{this, nullptr, nullptr, [](void*, uint32_t, uint32_t gen) -> uint8_t { return gen == 1; },
                          nullptr};
    if (!frame->prepare(
            paint,
            [](void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
              auto& self = *static_cast<CatalogUiActivity*>(raw);
              if (c.resource == 0x80000001) {
                const auto& p = self.presented;
                return frame.screenHeader(c, clip, p.title, nullptr, true, p.search ? &icon_search_32 : nullptr,
                                          &p.receipt.status);
              }
              SleepListLeaf leaf;
              return describe(raw, c, leaf) && freezeListLeaf(self.renderer, frame, c, clip, leaf);
            },
            true) ||
        !frame->install())
      return false;
    next = popup->next;
    stageCatalogHits(popup->hits);
    publishRustScene(popup->scene);
  }
  renderer.displayBuffer(HalDisplay::FAST_REFRESH);
  presented.popup = selection;
  presented.receipt = commit;
  frame->record(presented.receipt);
  frame->publishRecord();
  return true;
}

bool CatalogUiActivity::replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* rows,
                               bool repeat) {
  auto& self = *static_cast<CatalogUiActivity*>(owner);
  const auto& receipt = self.presented.receipt;
  if (self.renderer.presentationSource() != &receipt.source) return false;
  XpUiScene scene{self.commands.get(), nullptr, nullptr, 1, receipt.commands, 0, 0, XP_UI_NONE, 0};
  std::unique_ptr<PopupScene> popup;
  std::unique_ptr<ListBandPresentation> frame;
  {
    ResourceLock lock(self);
    if (self.presented.popup) {
      popup = makeUniqueNoThrow<PopupScene>();
      auto state = self.paintState;
      state.popup = self.presented.popup;
      if (!popup || !self.buildPopupScene(*popup, state) || popup->scene.command_count != receipt.commands)
        return false;
      scene = popup->scene;
    }
    if (repeat && rows)
      return captureSleepList(self.renderer, scene.commands, scene.command_count, receipt, owner, describe, *rows);
    frame = makeUniqueNoThrow<ListBandPresentation>(self.renderer, scene);
    if (!frame) return false;
    frame->replay(receipt);
    const XpUiPaint paint{owner, nullptr, nullptr, [](void*, uint32_t, uint32_t gen) -> uint8_t { return gen == 1; },
                          nullptr};
    if (!frame->prepare(
            paint,
            [](void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
              auto& self = *static_cast<CatalogUiActivity*>(raw);
              SleepListLeaf leaf;
              return describe(raw, c, leaf) && freezeListLeaf(self.renderer, frame, c, clip, leaf);
            },
            true) ||
        !frame->reproducesOriginal())
      return false;
  }
  return ListBandPresentation::deliver(std::move(frame), use, context, rows);
}
#endif
void CatalogUiActivity::render(RenderLock&&) {
  XpUiRect region{};
#if FREEINK_BAND_ONLY
  const auto previous = ListBandPresentation::previousProgress(renderer, presented.receipt);
#endif
  const auto progressRegion = [&]() -> XpUiRect {
    const auto margin = catalogContentMargin();
    return {0, margin.top, int16_t(renderer.getScreenWidth()),
            int16_t(renderer.getScreenHeight() - margin.top - margin.bottom)};
  };
  XpUiScene scene{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath() && renderCatalogPopup()) return;
  std::unique_ptr<ListBandPresentation> bands;
  ListBandPresentation::Receipt receipt{};
  std::unique_ptr<const char*[]> labels;
#endif
  {
    ResourceLock resources(*this);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (display.usesBandPath()) {
      forgetListPresentation();
      overflowLabels.reset();
      new (&nextHits) XpUiCatalogHits{};
    }
#endif
    if (!buildRustScene(scene)) {
      rejectRustScene();
      LOG_ERR("RUI", "Cannot build scene in %s", name.c_str());
      return;
    }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    const auto paint = rustResources();
    const bool saveError = paintState.kind == XP_UI_CATALOG_EDITOR && paintState.save_error && scene.command_count &&
                           scene.commands[scene.command_count - 1].resource == 0x80000002;
    if (display.usesBandPath() && (!paintState.save_error || saveError) && !paintState.popup) {
      bands = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
      if (bands) {
        receipt.source = {this, replay};
        receipt.commands = scene.command_count;
        bands->record(receipt);
      }
      const auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
        auto& self = *static_cast<CatalogUiActivity*>(p);
        switch (c.resource) {
          case 0x80000001: {
            const bool search = self.paintState.kind >= XP_UI_CATALOG_BROWSER &&
                                self.paintState.mode == XP_UI_CATALOG_BROWSING && self.hasSearch();
            return frame.screenHeader(c, clip, self.headerTitle(), nullptr, true, search ? &icon_search_32 : nullptr);
          }
          case 0x80000002:
            if (self.paintState.kind == XP_UI_CATALOG_EDITOR && self.paintState.save_error) {
              return frame.stamp(
                  [](void* owner, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
                    auto& form = *static_cast<CatalogUiActivity*>(owner);
                    form.CatalogUiActivity::drawFooter();
                    const auto* message = tr(STR_ERROR_GENERAL_FAILURE);
                    const auto box = BaseTheme::popupBounds(form.renderer, message);
                    BaseTheme::paintPopup(form.renderer, message, box);
                  },
                  p, c, clip);
            }
            return frame.stamp(self.rustResources().resource, p, c, clip);
          case 0x80000010:
          case 0x80000011:
          case 0x80000012:
          case 0x80000013:
            return frame.stamp(self.rustResources().resource, p, c, clip);
          case 0x80000017: {
            const auto* url = self.catalogText(0x80000014);
            return url && QrUtils::freeze(frame, self.renderer, url, c, clip);
          }
          default:
            return frame.text(c, clip, self.text(c.resource));
        }
      };
      if (bands && (!bands->prepare(paint, freeze, true) || !bands->install())) bands.reset();
    }
    if (bands) {
      // The label receipt reuses nextHits. Input opens only after capture succeeds.
      stageCatalogHits(nextHits);
      labels = makeUniqueNoThrow<const char*[]>(scene.command_count);
      if (!labels || !captureCatalogLabels(scene, labels.get())) {
        rejectRustScene();
        return;
      }
#if FREEINK_BAND_ONLY
      if (display.supportsProgressWindow() && paintState.mode == XP_UI_CATALOG_DOWNLOADING) {
        region = progressRegion();
        if (!bands->progressWindow(region, previous)) region = {};
      }
#endif
      if (saveError) {
        renderer.displayBuffer(HalDisplay::FAST_REFRESH);
        LOG_INF("FBF", "OPDS save-error popup bands=%u", bands->bands());
      }
    }
#if FREEINK_UC8253_RESIDENT_ONLY
    else if (display.usesBandPath()) {
      rejectRustScene();
      return;
    }
#endif
#endif
#if !FREEINK_BAND_ONLY
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (!bands)
#endif
    {
      const auto visit = paintState.mode == XP_UI_CATALOG_DOWNLOADING ? activityManager.visit() : 0;
      if (visit && downloadVisit == visit) {
        region = progressRegion();
      }
      downloadVisit = 0;
      if (!drawProgressWindow(scene, rustResources(), region)) {
        rejectRustScene();
        LOG_ERR("RUI", "Invalid scene in %s", name.c_str());
        return;
      }
      downloadVisit = visit;
    }
#endif
    publishRustScene(scene);
  }
  if (region.h)
    renderer.displayWindow(region.x, region.y, region.w, region.h);
  else
    renderer.displayBuffer(HalDisplay::FAST_REFRESH);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (bands) {
    for (unsigned i = 0; i < scene.command_count; ++i) {
      if (commands[i].kind == XP_UI_TEXT_HANDLE && labels[i]) {
        commands[i].resource = reinterpret_cast<uint32_t>(labels[i]);
      }
    }
    presented.receipt = receipt;
    bands->record(presented.receipt);
    bands->publishRecord();
    LOG_INF("FBF", "%s bands=%u", name.c_str(), bands->bands());
  }
#endif
}
int CatalogUiActivity::selectedIndex() const {
  ModelLock lock(*const_cast<CatalogUiActivity*>(this));
  return ui.list.selected;
}
void CatalogUiActivity::selectIndex(int i) {
  ModelLock lock(*this);
  xp_ui_catalog_select(&ui, XP_UI_CATALOG_FOLLOW, i);
}
void CatalogUiActivity::resetSelection() {
  ModelLock lock(*this);
  xp_ui_catalog_select(&ui, XP_UI_CATALOG_RESET, 0);
}
void CatalogUiActivity::closeRouting() {
  ModelLock lock(*this);
  publication.ready = false;
}
XpUiInterest CatalogUiActivity::rustInterest(uint32_t now) const { return xp_ui_catalog_interest(&ui, now); }
XpUiEffect CatalogUiActivity::updateRust(const XpUiInput& source) {
  touchActivated = false;
  auto input = source;
  if (publication.ready && input.touch_flags) {
    XpUiInteraction hit{};
    input.action = 0;
    if (xp_ui_catalog_hit(&publishedHits, input.touch_x, input.touch_y, &hit)) {
      if (source.action == XP_UI_CATALOG_UNINSTALL) {
        if (hit.action == 1 && !ui.popup) input.action = XP_UI_CATALOG_UNINSTALL;
      } else {
        input.action = hit.action;
      }
      input.value = hit.value;
    }
    if (source.action == XP_UI_CATALOG_UNINSTALL && !input.action) input.touch_flags = 0;
  } else if (ui.popup || source.action == XP_UI_CATALOG_UNINSTALL) {
    input.touch_flags = 0;
  }
  const bool popupWasOpen = ui.popup != 0;
  const auto effect = xp_ui_catalog_update(&ui, &input, listCount(), hasSearch(), pageLinks());
  touchActivated = input.action && (input.touch_flags & XP_UI_TOUCH_RELEASED) &&
                   (effect.kind == XP_UI_ACTIVATE || effect.kind == XP_UI_CATALOG_SEARCH ||
                    effect.kind == XP_UI_CATALOG_PAGE || effect.kind == XP_UI_CATALOG_CANCEL_TRANSFER ||
                    effect.kind == XP_UI_CATALOG_UNINSTALL || effect.kind == XP_UI_CATALOG_HUB_OPTION);
  if (popupWasOpen && !ui.popup && effect.invalidate && (input.touch_flags & XP_UI_TOUCH_RELEASED)) {
    touchActivated = true;
  }
  return effect;
}
void CatalogUiActivity::applyRustEffect(const XpUiEffect& e) {
  if (touchActivated)
    haptic_feedback::touchAction(e.kind == XP_UI_CATALOG_UNINSTALL);
  else if (e.kind == XP_UI_CATALOG_UNINSTALL)
    mappedInput.wasLongPressed(MappedInputManager::Button::Confirm, 1000);
  switch (e.kind) {
    case XP_UI_CANCEL:
      onBackButton();
      break;
    case XP_UI_ACTIVATE:
      activateIndex(e.value);
      break;
    case XP_UI_SCROLL:
      LOG_DBG("LIST", "%s swipe delta=%d count=%d", name.c_str(), int(e.value), listCount());
      break;
    default:
      catalogEffect(e);
      break;
  }
}
MappedInputManager::Labels CatalogUiActivity::footerLabels() {
  return mappedInput.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
}
void CatalogUiActivity::drawFooter() {
  const auto labels = footerLabels();
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}
const char* CatalogUiActivity::catalogText(uint32_t h) const {
  switch (h) {
    case 0x80000004:
      return ui.kind == XP_UI_CATALOG_SERVERS ? tr(STR_NO_SERVERS) : tr(STR_NO_ENTRIES);
    case 0x80000005:
      return tr(STR_ERROR_MSG);
    case 0x80000007:
      return tr(STR_TAP_TO_RETRY);
    case 0x80000008:
      return tr(STR_DOWNLOADING);
    case 0x8000000a:
      return tr(STR_CANCEL);
    case 0x8000000b:
      return tr(STR_CALIBRE_URL_HINT);
    default:
      return nullptr;
  }
}
const char* CatalogUiActivity::text(uint32_t h) const {
  if (h >= 0x80000000) return catalogText(h);
  XpUiCatalogRow row{};
  if (h == 0 || !rowAt((h - 1) / 4, row)) return nullptr;
  switch ((h - 1) % 4) {
    case 0:
      return row.label;
    case 1:
      return row.subtitle;
    case 2:
      return row.value;
    default:
      return row.heading;
  }
}
bool CatalogUiActivity::buildRustScene(XpUiScene& scene) { return buildCatalogScene(scene); }
void CatalogUiActivity::rustSceneFailed() {
  touchActivated = false;
  ui.list.active = -1;
  ui.list.pending_scroll = 0;
  ui.list.last_repeat = 0;
  ui.search_pending = 0;
  ui.long_press = 0;
}
bool CatalogUiActivity::buildCatalogScene(XpUiScene& scene) {
  if (!commands && !reserveCommands(capacity)) return false;
  if (listCount() < 0 || listCount() > UINT16_MAX) return false;
  XpUiCatalogState snapshot{};
  {
    ModelLock lock(*this);
    snapshot = ui;
    paintState = snapshot;
  }
  prepareRows();
  fillCatalogLayout(layout);
  const auto resources = catalogResources();
  for (;;) {
    const XpUiBuffer buffer{commands.get(), nullptr, capacity, 0};
    const auto result = xp_ui_catalog_view(&snapshot, &layout, &resources, &buffer, &next, &scene, &nextHits);
    if (result == 1) return true;
    if (result != 2 || !reserveCommands(capacity + 16)) return false;
  }
}
void CatalogUiActivity::fillCatalogLayout(XpUiCatalogLayout& layout) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  const auto device = target.deviceContext();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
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
  layout.title_font = fonts.titleFontId;
  if (ui.kind == XP_UI_CATALOG_BROWSER && catalogText(XP_UI_CATALOG_TRUNCATION)) {
#ifdef OMIT_FONTS
    layout.notice_font = NOTOSANS_14_FONT_ID;
#else
    layout.notice_font = NOTOSANS_12_FONT_ID;
#endif
  }
  layout.top_padding = m.topPadding;
  layout.header_height = m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.tab_height = m.tabBarHeight;
  layout.side_padding = ui.kind == XP_UI_CATALOG_EDITOR ? m.headerSidePadding : m.contentSidePadding;
  layout.touch = mappedInput.hasTouch();
  const auto& tokens = refreshSharedUiThemeTokens(target);
  layout.space_md = tokens.spaceMd;
  layout.button_height = tokens.rowHeight;
  layout.control_radius = tokens.controlRadius;
  layout.popup_padding = m.optionPopupInnerPadding;
  layout.popup_gap = m.optionPopupItemSpacing;
  layout.popup_side_margin = m.optionPopupDialogSideMargin;
  layout.selection_padding = m.optionPopupSelectionVPadding;
  layout.popup_radius = m.popupCornerRadius;
  layout.popup_border = m.popupFrameThickness;
  layout.search_button = searchButtonRect(tokens.minTouchSize);
  layout.search = hasSearch();
  layout.pages = pageLinks();
  pageNumbers(layout.page_current, layout.page_total);
}
XpUiCatalogResources CatalogUiActivity::catalogResources() {
  return {this,
          [](void* p, uint16_t i, XpUiCatalogRow* out) -> uint8_t {
            return static_cast<CatalogUiActivity*>(p)->rowAt(i, *out);
          },
          [](void* p, uint32_t h) { return static_cast<CatalogUiActivity*>(p)->text(h); },
          [](void* p, const char* s, int32_t f, uint8_t b) -> int32_t {
            return static_cast<CatalogUiActivity*>(p)->renderer.getTextWidth(f, s,
                                                                             static_cast<EpdFontFamily::Style>(b));
          },
          [](void* p, const char* s, int32_t f, uint8_t b, uint8_t lines, int16_t w) -> int32_t {
            auto& self = *static_cast<CatalogUiActivity*>(p);
            self.target.setFont(0, f);
            fui::TextStyle style;
            style.font = 0;
            style.bold = b;
            style.maxLines = lines;
            return fui::measureWrappedText(self.target, s, style, w).height;
          },
          [](void* p, int32_t f) -> int32_t { return static_cast<CatalogUiActivity*>(p)->renderer.getLineHeight(f); },
          static_cast<uint16_t>(listCount()),
          0};
}
void CatalogUiActivity::rustPublished() {
  xp_ui_catalog_publish(&ui, &next, paintState.list.pending_scroll);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) return;
#endif
  publishedHits = nextHits;
}
XpUiPaint CatalogUiActivity::rustResources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t h, uint32_t g) -> uint8_t {
            if (g != 1) return false;
            return h == 0x80000001 || h == 0x80000002 || (h >= 0x80000010 && h <= 0x80000013) || h == 0x80000017 ||
                   static_cast<CatalogUiActivity*>(p)->text(h) != nullptr;
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
            auto& self = *static_cast<CatalogUiActivity*>(p);
            if (c->resource == 0x80000001) {
              self.paintHeader(c->rect);
              return;
            }
            if (c->resource == 0x80000002) {
              self.drawFooter();
              if (self.ui.kind == XP_UI_CATALOG_EDITOR && self.ui.save_error)
                GUI.drawPopup(self.renderer, tr(STR_ERROR_GENERAL_FAILURE));
              return;
            }
            if (c->resource >= 0x80000010 && c->resource <= 0x80000013) {
              static constexpr const freeink::Icon* icons[] = {&icon_page_first_32, &icon_page_prev_32,
                                                               &icon_page_next_32, &icon_page_last_32};
              auto r = c->rect;
              self.target.bitmap({r.x, r.y, r.w, r.h}, fui::bitmapFromIcon(*icons[c->resource - 0x80000010]),
                                 fui::BitmapMode::Contain, fui::Paint::solid(fui::Color::Black));
              return;
            }
            if (c->resource == 0x80000017) {
              self.paintCatalogResource(*c);
              return;
            }
            self.renderer.drawUiText(*c, clip, self.text(c->resource));
          }};
}
void CatalogUiActivity::paintHeader(XpUiRect r) {
  if (ui.kind < XP_UI_CATALOG_BROWSER) {
    GUI.drawHeader(renderer, Rect{r.x, r.y, r.w, r.h}, headerTitle());
    return;
  }
  paintBrowserHeader();
}
void CatalogUiActivity::paintBrowserHeader() {
  // Reuse the shared chrome instantiation while Rust owns content and routing.
  const auto fonts = uiScaleSpec();
  fui::GfxRendererFrame<24> frame(renderer, fonts.smallFontId, fonts.bodyFontId, fonts.titleFontId);
  frame.target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  const auto& theme = refreshSharedUiThemeTokens(frame.target);
  UiAppHost::UiScreen screen(frame.frame, theme);
  const bool search = paintState.mode == XP_UI_CATALOG_BROWSING && hasSearch();
  catalogScreenHeader(screen, renderer, headerTitle(), search ? fui::bitmapFromIcon(icon_search_32) : fui::BitmapRef{},
                      search ? XP_UI_CATALOG_SEARCH : fui::NO_ACTION);
}

XpUiRect CatalogUiActivity::searchButtonRect(int16_t minimum) const {
  // Keep the SDK header descriptor off the Rust layout call chain's stack.
  fui::HeaderProps header;
  GUI.applyHeaderStatus(renderer, header);
  const auto& m = UITheme::getInstance().getMetrics();
  const int16_t width = renderer.getScreenWidth(), height = renderer.getScreenHeight();
  const auto band = BaseTheme::headerBand(
      renderer, {0, static_cast<int16_t>(m.topPadding), width, static_cast<int16_t>(m.headerHeight)}, header);
  const auto rect = fui::ensureMinTouchRect(
      {static_cast<int16_t>(band.right() - 12 - header.trailingSize),
       static_cast<int16_t>(band.y + 4 + header.actionOffsetY), header.trailingSize, header.trailingSize},
      minimum, {0, 0, width, height});
  return {rect.x, rect.y, rect.width, rect.height};
}

void CatalogUiActivity::cancelRejectedInput(const XpUiInput& input) {
  if (!(input.released & XP_UI_BACK)) return;
  XpUiInput back{};
  back.released = XP_UI_BACK;
  XpUiEffect effect{};
  {
    ModelLock lock(*this);
    effect = updateRust(back);
  }
  applyRustEffect(effect);
}

bool CatalogUiActivity::rustSceneCurrent() const {
  return ui.kind == paintState.kind && ui.mode == paintState.mode && ui.popup == paintState.popup;
}
