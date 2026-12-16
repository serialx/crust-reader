#include "BootUiActivity.h"

#include <BoardConfig.h>
#include <Branding.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>

#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstddef>

#include "SleepFrame.h"
#include "components/BootSplashPresentation.h"
#include "components/ResidentImageFrame.h"
#include "components/SimpleScreenPresentation.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "images/Logo120.h"
#include "images/MoonIcon.h"

static_assert(XP_UI_BOOT_XTC_PIXELS == 12 && XP_UI_BOOT_XTC_PAGE == 8);
static_assert(sizeof(XpUiXtcDiagnostics) == 2 * sizeof(void*) && alignof(XpUiXtcDiagnostics) == alignof(void*) &&
              offsetof(XpUiXtcDiagnostics, outside) == sizeof(void*));
static_assert(sizeof(XpUiSleepPlan) == 8 && offsetof(XpUiSleepPlan, overlay_cover) == 7);
static_assert(sizeof(XpUiImageState) == 12 && offsetof(XpUiImageState, can_set_cover) == 8);
static_assert(sizeof(XpUiXtcState) == 4);
static_assert(sizeof(XpUiImagePlacement) == 16 && offsetof(XpUiImagePlacement, crop_x) == 8);
static_assert(alignof(XpUiImagePlacement) == 4 && offsetof(XpUiImagePlacement, crop_x) == 8 &&
              offsetof(XpUiImagePlacement, crop_y) == 12);
static_assert(sizeof(XpUiBootLayout) == 36 && offsetof(XpUiBootLayout, view) == 30);
static_assert(MOONICON_WIDTH == 48 && MOONICON_HEIGHT == 48);

const char* BootUiActivity::resourceText(const uint32_t handle) const {
  if (!activeView) return nullptr;
  switch (handle) {
    case XP_UI_BOOT_VERSION:
      return CROSSPOINT_VERSION;
    case XP_UI_BOOT_TITLE:
      return CRUST_PRODUCT_NAME;
    case XP_UI_BOOT_SUBTITLE:
      return activeView->subtitle;
    case XP_UI_BOOT_REASON:
      return tr(STR_CRASH_REASON);
    case XP_UI_BOOT_ERROR:
      return activeView->error;
  }
  if (handle >= XP_UI_BOOT_DESCRIPTION && handle < XP_UI_BOOT_DESCRIPTION + 10 && activeView->description &&
      handle - XP_UI_BOOT_DESCRIPTION < activeView->description->size())
    return (*activeView->description)[handle - XP_UI_BOOT_DESCRIPTION].c_str();
  if (handle >= XP_UI_BOOT_PANIC && handle < XP_UI_BOOT_PANIC + 5 && activeView->panic &&
      handle - XP_UI_BOOT_PANIC < activeView->panic->size())
    return (*activeView->panic)[handle - XP_UI_BOOT_PANIC].c_str();
  return nullptr;
}
XpUiPaint BootUiActivity::rustResources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t handle, uint32_t generation) -> uint8_t {
            const auto& self = *static_cast<BootUiActivity*>(p);
            return generation == 1 &&
                   ((handle >= XP_UI_BOOT_LOGO && handle <= XP_UI_BOOT_HINTS) || handle == XP_UI_BOOT_IMAGE_BUTTONS ||
                    handle == XP_UI_BOOT_FIRST_HINT || self.resourceText(handle));
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
            auto& self = *static_cast<BootUiActivity*>(p);
            const auto& c = *command;
            if (c.kind == XP_UI_TEXT_HANDLE) {
              self.renderer.drawUiText(c, clip, self.resourceText(c.resource));
              return;
            }
            const auto previous = self.renderer.getClipRect();
            self.renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
            switch (c.resource) {
              case XP_UI_BOOT_LOGO:
                self.renderer.drawImage(Logo120, c.rect.x, c.rect.y, c.rect.w, c.rect.h);
                break;
              case XP_UI_BOOT_MOON_ICON:
                self.renderer.drawImage(MoonIcon, c.rect.x, c.rect.y, c.rect.w, c.rect.h);
                break;
              case XP_UI_BOOT_HEADER:
                GUI.drawHeader(self.renderer, Rect{c.rect.x, c.rect.y, c.rect.w, c.rect.h}, tr(STR_CRASH_TITLE),
                               nullptr, false);
                break;
              case XP_UI_BOOT_HINTS:
                self.BootUiActivity::drawBootHints();
                break;
              case XP_UI_BOOT_IMAGE_BUTTONS:
                self.drawBootHints();
                break;
              case XP_UI_BOOT_FIRST_HINT: {
                const auto labels = self.mappedInput.mapLabels(tr(STR_BACK), "", "", "");
                GUI.drawButtonHints(self.renderer, labels.btn1, "", "", "");
                break;
              }
            }
            self.renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
          }};
}
template <uint16_t Capacity>
__attribute__((noinline)) bool BootUiActivity::paintBootViewWithCapacity(const XpUiBootView view,
                                                                         const XpUiRefresh refresh,
                                                                         const ViewData& data, const uint16_t flags) {
  // Keep the crash arena off the stack of entry-only image and sleep views.
  XpUiCommand commands[Capacity]{};
  const XpUiBuffer buffer{commands, nullptr, Capacity, 0};
  return paintBootViewInto(view, refresh, data, flags, buffer);
}

bool BootUiActivity::paintBootView(const XpUiBootView view, const XpUiRefresh refresh, const ViewData& data,
                                   const uint16_t flags) {
  switch (view) {
    case XP_UI_BOOT_SPLASH:
      return paintBootViewWithCapacity<5>(view, refresh, data, flags);
    case XP_UI_BOOT_SLEEP:
      return paintBootViewWithCapacity<4>(view, refresh, data, flags);
    case XP_UI_BOOT_BLANK:
    case XP_UI_BOOT_MOON:
    case XP_UI_BOOT_IMAGE_HINTS:
    case XP_UI_BOOT_XTC_PAGE:
      return paintBootViewWithCapacity<1>(view, refresh, data, flags);
    case XP_UI_BOOT_CRASH:
      // Clear/header + 10 description lines + reason + 5 panic lines + hints.
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !(defined(XP_FBF_COMPARE) && XP_FBF_COMPARE)
      if (display.usesBandPath()) return paintCrashView(refresh, data, flags);
#endif
      return paintBootViewWithCapacity<19>(view, refresh, data, flags);
    case XP_UI_BOOT_IMAGE_ERROR:
      return paintBootViewWithCapacity<3>(view, refresh, data, flags);
    case XP_UI_BOOT_PAGE_ERROR:
      return paintBootViewWithCapacity<2>(view, refresh, data, flags);
  }
  return paintBootViewWithCapacity<1>(view, refresh, data, flags);
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
[[noreturn]] void bootAllocationFailed() {
  assert(false && "boot screen allocation failed");
  abort();
}
}  // namespace

[[gnu::noinline]] bool BootUiActivity::paintCrashView(XpUiRefresh refresh, const ViewData& data, uint16_t flags) {
  // The panel calls the painter synchronously. Keep the 19 commands off its render-task stack.
  constexpr uint16_t capacity = 19;
  auto commands = makeUniqueNoThrow<XpUiCommand[]>(capacity);
  if (!commands) {
    if (refresh == XP_UI_NONE) return false;
    bootAllocationFailed();
  }
  const XpUiBuffer buffer{commands.get(), nullptr, capacity, 0};
  return paintBootViewInto(XP_UI_BOOT_CRASH, refresh, data, flags, buffer, true);
}

[[gnu::noinline]] bool BootUiActivity::presentMoonScene(const XpUiScene& scene, DetachedRows& underlay) {
  if (scene.command_count != 1 || scene.commands[0].resource != XP_UI_BOOT_MOON_ICON) return false;
  struct Moon {
    BootUiActivity& activity;
    const XpUiCommand& icon;
    DetachedRows& page;
  } moon{*this, scene.commands[0], underlay};
  ResidentImageFrame frame(
      renderer,
      [](void* context, const XpGlyphTarget& target, uint8_t) {
        auto& m = *static_cast<Moon*>(context);
        const auto* rows = m.page.band(target.originY, target.rows);
        if (!rows) return false;
        memcpy(target.buffer, rows, target.bufferLen);
        m.activity.renderer.beginStripTarget(target.buffer, target.originY, target.rows);
        auto paint = m.activity.rustResources();
        paint.resource(paint.context, &target, &m.icon, m.icon.rect);
        m.activity.renderer.endStripTarget();
        return true;
      },
      &moon);
  if (!frame.install(display.isInverted())) return false;
  finishPaintedScene(scene, true);
  renderer.displayGrayscaleBase(HalDisplay::FAST_REFRESH);
  LOG_INF("SLP", "Quick Resume bands=%u", frame.bands());
  // The glass and file share the same frozen source. SD is idle during the panel transfer.
  HalFile file;
  bool saved = Storage.openFileForWrite("SLP", SLEEP_FRAME_FILE, file);
  for (int y = 0; saved && y < residentpanel::height(); y += underlay.bandHeight) {
    const int rows = std::min(underlay.bandHeight, residentpanel::height() - y);
    const size_t bytes = rows * residentpanel::stride();
    const auto* band = frame.logicalBand(y, rows);
    saved = band && file.write(band, bytes) == bytes;
  }
  if (file.isOpen()) saved = file.close() && saved;
  if (!saved) Storage.remove(SLEEP_FRAME_FILE);
  return true;
}

[[gnu::noinline]] bool BootUiActivity::reserveSleepScreen(SleepStandby& standby, bool dark) {
  standby.commands = makeUniqueNoThrow<XpUiCommand[]>(4);
  if (!standby.commands) return false;
  const XpUiBuffer buffer{standby.commands.get(), nullptr, 4, 0};
  return paintBootViewInto(XP_UI_BOOT_SLEEP, XP_UI_HALF, {.subtitle = tr(STR_SLEEPING), .standby = &standby},
                           dark ? darkSleep : 0, buffer);
}

[[gnu::noinline]] bool BootUiActivity::presentSleepScene(const XpUiScene& scene, const bool invert,
                                                         SleepStandby* standby) {
  {
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene, invert);
    auto freeze = [](void* context, ListBandPresentation& target, const XpUiCommand& command, XpUiRect clip) {
      auto& self = *static_cast<BootUiActivity*>(context);
      if (command.resource == XP_UI_BOOT_LOGO) {
        return target.stamp(self.rustResources().resource, context, command, clip);
      }
      return target.text(command, clip, self.resourceText(command.resource));
    };
    if (frame && frame->prepare(rustResources(), freeze) && frame->install()) {
      if (standby) {
        standby->frame = std::move(frame);
        display.swapIdleResidentSource(standby->parked);
        return true;
      }
      finishPaintedScene(scene, true);
      renderer.displayBuffer(HalDisplay::HALF_REFRESH);
      LOG_INF("SLP", "Sleep scene bands=%u", frame->bands());
      return true;
    }
  }
  return false;
}

[[gnu::noinline]] bool BootUiActivity::paintImageErrorBands(const XpUiScene& scene, ImageErrorReplay* replay) {
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  const auto capture = [](void* ctx, ListBandPresentation& target, const XpUiCommand& c, XpUiRect clip) {
    auto& self = *static_cast<BootUiActivity*>(ctx);
    return target.stamp(self.rustResources().resource, ctx, c, clip);
  };
  if (!frame || !frame->prepare(rustResources(), capture, true)) return false;
  if (replay) return ListBandPresentation::deliver(std::move(frame), replay->use, replay->context, replay->detached);
  if (!frame->install()) {
    LOG_DBG("BMP", "Band refusal: source-install (image error)");
    return false;
  }
  finishPaintedScene(scene, !deferPublication);
  LOG_DBG("BMP", "Image error bands=%u", frame->bands());
  return true;
}
#endif

// Keep the moon inside the bezel, including the arc at its lower edge.
static void positionMoon(const GfxRenderer& renderer, XpUiRect& rect) {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto& board = BoardConfig::ACTIVE;
  const int radius = board.bottomCornerRadius ? board.bottomCornerRadius : board.cornerRadius;
  const int d = std::max(0, radius - bottom);
  const int intrusion = static_cast<int>(std::ceil(radius - std::sqrt(static_cast<float>(radius * radius - d * d))));
  rect.x = std::max(left, intrusion);
  rect.y -= bottom;
}

bool BootUiActivity::paintBootViewInto(const XpUiBootView view, const XpUiRefresh refresh, const ViewData& data,
                                       const uint16_t flags, const XpUiBuffer& buffer, const bool crashBands) {
  const auto& m = UITheme::getInstance().getMetrics();
  XpUiBootLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.title_font = UI_10_FONT_ID;
  layout.small_font = SMALL_FONT_ID;
  layout.error_font = UI_12_FONT_ID;
  layout.side_padding = m.contentSidePadding;
  layout.top_padding = m.topPadding;
  layout.header_height = m.headerHeight;
  layout.spacing = m.verticalSpacing;
  layout.line_height = renderer.getLineHeight(UI_10_FONT_ID);
  layout.flags = flags;
  layout.view = view;
  layout.refresh = refresh;
  layout.description_lines = data.description ? data.description->size() : 0;
  layout.panic_lines = data.panic ? data.panic->size() : 0;
  XpUiScene scene{};
  activeView = &data;
  const XpUiBootMetrics metrics{
      this, [](void* p, uint32_t h, int32_t f, uint8_t s) {
        const auto& self = *static_cast<BootUiActivity*>(p);
        const char* text = self.resourceText(h);
        return static_cast<int32_t>(text ? self.renderer.getTextWidth(f, text, static_cast<EpdFontFamily::Style>(s))
                                         : -1);
      }};
  bool result = xp_ui_boot_view(&layout, &metrics, &buffer, &scene);
  if (result && view == XP_UI_BOOT_MOON && scene.command_count == 1) positionMoon(renderer, buffer.commands[0].rect);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (view == XP_UI_BOOT_IMAGE_ERROR && refresh == XP_UI_NONE && data.imageError) {
    const bool ready = result && paintImageErrorBands(scene, data.imageError);
    activeView = nullptr;
    return ready;
  }
#endif
  if (result) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !(defined(XP_FBF_COMPARE) && XP_FBF_COMPARE)
    if (view == XP_UI_BOOT_SPLASH && display.usesBandPath()) {
      if (!tryBandList(scene,
                       [](void* context, ListBandPresentation& frame, const XpUiCommand& command, XpUiRect clip) {
                         auto& self = *static_cast<BootUiActivity*>(context);
                         if (command.resource == XP_UI_BOOT_LOGO) {
                           return frame.stamp(self.rustResources().resource, context, command, clip);
                         }
                         return frame.text(command, clip, self.resourceText(command.resource));
                       }))
        bootAllocationFailed();
      renderer.publishPresentation(&renderer, BootSplashPresentation::replay);
      activeView = nullptr;
      return true;
    }
    if (crashBands) {
      const auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
        auto& self = *static_cast<BootUiActivity*>(p);
        if (c.resource == XP_UI_BOOT_HEADER) return frame.screenHeader(c, clip, tr(STR_CRASH_TITLE), nullptr, false);
        if (c.resource == XP_UI_BOOT_HINTS) return frame.stamp(self.rustResources().resource, p, c, clip);
        return frame.text(c, clip, self.resourceText(c.resource));
      };
      auto& request = *data.crash;
      if (refresh == XP_UI_NONE) {
        result = scene.command_count == request.receipt.commands &&
                 replayList(buffer, request.receipt, freeze, request.use, request.context, request.detached);
      } else if (!tryBandList(scene, freeze, &request.receipt, request.replay)) {
        bootAllocationFailed();
      }
      activeView = nullptr;
      return result;
    }
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (view == XP_UI_BOOT_MOON && data.underlay) {
      result = presentMoonScene(scene, *data.underlay);
      activeView = nullptr;
      return result;
    }
    if ((view == XP_UI_BOOT_SLEEP || view == XP_UI_BOOT_BLANK) && refresh == XP_UI_HALF) {
      scene.refresh = XP_UI_NONE;
      result = presentSleepScene(scene, flags & darkSleep, view == XP_UI_BOOT_SLEEP ? data.standby : nullptr);
      activeView = nullptr;
      return result;
    }
#endif
#if FREEINK_DEVICE_X3 && defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
    if (view == XP_UI_BOOT_CRASH && display.usesBandPath()) {
      using Result = SimpleScreenPresentation::Result;
      // A refused capture must release its stack before the ordinary header draws.
      const auto compare = [&]() __attribute__((noinline)) {
        SimpleScreenPresentation frame(renderer, scene, rustResources(), XP_UI_BOOT_HEADER, XP_UI_BOOT_HINTS,
                                       {&mappedInput, [](const void* owner) {
                                          return static_cast<const MappedInputManager*>(owner)->mapLabels(tr(STR_BACK),
                                                                                                          "", "", "");
                                        }});
        frame.useSceneChromeClip();
        if (!frame.prepareHeader(tr(STR_CRASH_TITLE), nullptr, false)) return Result::Unavailable;
        return frame.paintBuffered() ? Result::Painted : Result::Rejected;
      };
      switch (compare()) {
        case Result::Unavailable:
          result = paintRustScene(scene);
          break;
        case Result::Painted:
          finishPaintedScene(scene, true);
          break;
        case Result::Rejected:
          result = false;
          break;
      }
    } else
#endif
    {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if (view == XP_UI_BOOT_IMAGE_ERROR && refresh == XP_UI_HALF && display.usesBandPath()) {
        const bool presented = paintImageErrorBands(scene, nullptr);
        if (data.imageError) data.imageError->presented = presented;
        result = presented || paintRustScene(scene, !deferPublication);
      } else
#endif
        result = paintRustScene(scene, !deferPublication);
    }
  }
  activeView = nullptr;
  if (!result) {
    viewsValid = false;
    rejectRustScene();
    LOG_ERR("RUI", "Cannot build boot/image scene");
  }
  return result;
}

void BootUiActivity::drawBootHints() {
  const auto labels = mappedInput.mapLabels(tr(STR_BACK), "", "", "");
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}
