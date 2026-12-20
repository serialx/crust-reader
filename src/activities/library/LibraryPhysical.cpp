#include <BoardConfig.h>
#include <FreeInkUIIcon.h>
#include <GfxRenderer.h>
#include <xp_library_physical.h>

#include "components/OptionPopup.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PreparedGfxTarget.h>

#include "components/NavigationList.h"
#include "components/RecordingUiTarget.h"
#include "components/SleepListSource.h"
#endif
#include <HalStorage.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <Memory.h>

#include <algorithm>
#include <cstdio>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "components/UiHeader.h"
#include "components/icons/headerIcons.h"
#include "components/icons/listIcons.h"
#include "components/icons/search32.h"
#include "fontIds.h"
#include "util/BookCacheUtils.h"

namespace fui = freeink::ui;

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
const XpLibraryStorage XP_LIBRARY_STORAGE{
    [](void* file) {
      return Storage.openFileForRead("LIBIDX", library::libraryIndexPath(), *static_cast<HalFile*>(file));
    },
    [](const uint8_t* path) -> uint32_t {
      HalFile file;
      return Storage.openFileForRead("LIB", reinterpret_cast<const char*>(path), file) ? file.fileSize() : 0;
    },
    nullptr,
    sleepImageChanged,
    []([[maybe_unused]] const uint8_t* path) {
      LOG_ERR("BookCache", "Failed to clear cache after deleting book: %s", reinterpret_cast<const char*>(path));
    },
    [](void*, const uint8_t* failed) {
      if (failed) LOG_ERR("LIB", "cannot delete %s", reinterpret_cast<const char*>(failed));
    },
    [] { LOG_ERR("LIBIDX", "OOM: %u-byte lookup chunk", 4096u); }};

struct LibraryHeader {
  LibraryHeader(const char* text, XpLibraryHeader& hits)
      : renderer(::renderer), textTarget(makeUiTarget(renderer)), title(text), frame(hits) {}
  GfxRenderer& renderer;
  fui::GfxRendererTarget textTarget;
  const char* title;
  XpLibraryHeader& frame;
  struct {
    fui::HeaderProps props;
    fui::InteractionBuffer<24> controls;
  } headerScratch{};
  const char* headerTitle() const { return title; }
  void paintHeader(const XpUiCommand&);
  fui::Rect prepareHeader(const XpUiCommand&, const HeaderSample* = nullptr);
  void drawHeader(fui::Rect, fui::DrawTarget&, bool);
};
static_assert(sizeof(LibraryHeader) <= sizeof(XpLibraryHeader::scratch));
static_assert(alignof(LibraryHeader) <= alignof(uintptr_t));

void LibraryHeader::paintHeader(const XpUiCommand& command) { drawHeader(prepareHeader(command), textTarget, true); }

namespace {
[[gnu::always_inline]] inline fui::Rect libraryHeaderProps(const GfxRenderer& renderer, const XpUiCommand& command,
                                                           const char* title, const HeaderSample* sample,
                                                           fui::HeaderProps& header) {
  const auto& theme = *sharedUiThemeCell().load(std::memory_order_acquire);
  header.title = title;
  header.titleText = theme.titleText;
  header.titleText.align = theme.headerTitleAlign;
  header.sidePadding = theme.headerSidePadding;
  header.minTouchSize = theme.minTouchSize;
  header.styles = theme.popup;
  if (header.styles.normal.border.kind == fui::PaintKind::None && theme.headerUnderline > 0) {
    header.styles.normal.border = fui::Paint::solid(fui::Color::Black);
    header.styles.normal.borderWidth = theme.headerUnderline;
  }
  header.trailingStyles = fui::plainStyles(fui::Paint::solid(fui::Color::Black));
  header.borderEdges = fui::EdgeBottom;
  GUI.applyHeaderStatus(renderer, header, sample);
  if (command.style & 1) {
    header.leadingIcon = fui::bitmapFromIcon(icon_header_back_32);
    header.leadingAction = 6;
  }
  if (command.style & 2) {
    header.trailingIcon = fui::bitmapFromIcon(icon_search_32);
    header.trailingAction = 4;
  }
  if (command.style & 4) {
    header.trailingAdjacentIcon = fui::bitmapFromIcon(icon_refresh_cw_32);
    header.trailingAdjacentAction = 5;
  }
  const auto& r = command.rect;
  return BaseTheme::headerBand(renderer, {r.x, r.y, r.w, r.h}, header);
}

}  // namespace

fui::Rect LibraryHeader::prepareHeader(const XpUiCommand& command, const HeaderSample* sample) {
  std::destroy_at(&headerScratch.props);
  return libraryHeaderProps(renderer, command, headerTitle(), sample, *std::construct_at(&headerScratch.props));
}

inline __attribute__((always_inline)) void LibraryHeader::drawHeader(fui::Rect band, fui::DrawTarget& target,
                                                                     bool publish) {
  const auto& header = headerScratch.props;
  const auto device = textTarget.deviceContext();
  static constexpr fui::InputSnapshot input{};
  std::destroy_at(&headerScratch.controls);
  auto& controls = *std::construct_at(&headerScratch.controls);
  fui::Frame<24> surface(target, device, input, controls);
  paintUiHeader(surface, band, header);
  if (!publish) return;
  frame.headerCount = std::min<size_t>(controls.count(), 3);
  for (uint8_t i = 0; i < frame.headerCount; ++i) {
    const auto& c = controls.data()[i];
    frame.headerControls[i] = {
        {c.rect.x, c.rect.y, c.rect.width, c.rect.height}, c.value, static_cast<uint8_t>(c.action), {0, 0, 0}};
  }
}

// End header painter
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
bool librarySleepHeader(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                        const SleepListLeaf& leaf) {
  const auto* sample = frame.savedHeader();
  if (!sample) return false;
  struct Chrome {
    fui::HeaderProps props{};
    fui::Rect band{};
    PreparedGfxTarget target;
    fui::DeviceContext device;
    Chrome(GfxRenderer& renderer, const UIScaleSpec& fonts)
        : target(renderer, fonts.smallFontId, fonts.bodyFontId, fonts.titleFontId, SMALL_FONT_ID),
          device(makeUiTarget(renderer).deviceContext()) {}
  };
  auto chrome = makeUniqueNoThrow<Chrome>(renderer, uiScaleSpec());
  if (!chrome) return false;
  chrome->band = libraryHeaderProps(renderer, c, leaf.labels[0], sample, chrome->props);
  return frame.captureHeader(
      [](void* raw, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
        auto& chrome = *static_cast<Chrome*>(raw);
        fui::InteractionBuffer<1> hits;
        fui::InputSnapshot input{};
        fui::Frame<1> surface(chrome.target.targetForPass(), chrome.device, input, hits);
        fui::header(surface, chrome.band, chrome.props);
      },
      chrome.get(), c, clip);
}

bool librarySleepMark(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                      const SleepListLeaf& leaf) {
  struct Mark {
    GfxRenderer& renderer;
    const SleepListLeaf& leaf;
  } mark{renderer, leaf};

  return frame.stamp(
      [](void* raw, const XpGlyphTarget*, const XpUiCommand* cmd, XpUiRect clip) {
        const auto& mark = *static_cast<Mark*>(raw);
        const auto r = cmd->rect;
        if (mark.leaf.labels[0]) {
          GUI.drawHelpText(mark.renderer, Rect{r.x, r.y, r.w, r.h}, mark.leaf.labels[0]);
          return;
        }
        const auto saved = mark.renderer.getClipRect();
        mark.renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
        auto target = makeUiTarget(mark.renderer);
        const auto ink = fui::Paint::solid(cmd->paint == 1 ? fui::Color::White : fui::Color::Black);
        const int16_t right = r.x + 6, mid = r.x + 3, bottom = r.y + 6;
        if (mark.leaf.back)
          target.triangle({r.x, r.y}, {right, r.y}, {mid, bottom}, ink);
        else
          target.triangle({mid, r.y}, {r.x, bottom}, {right, bottom}, ink);
        mark.renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
      },
      &mark, c, clip);
}
}  // namespace

bool describeLibraryLeaf(const XpUiCommand& c, const char* text, SleepListLeaf& leaf) {
  const auto h = c.resource;
  leaf.labels[0] = text;
  if (h == XP_UI_LIBRARY_HEADER)
    leaf.custom = librarySleepHeader;
  else if (h == XP_UI_LIBRARY_UP || h == XP_UI_LIBRARY_DOWN ||
           (h > XP_UI_LIBRARY_HELP && h <= XP_UI_LIBRARY_HELP + 4)) {
    leaf.custom = librarySleepMark;
    leaf.back = h == XP_UI_LIBRARY_DOWN;
  } else
    return false;
  leaf.kind = SleepListLeaf::Kind::Custom;
  return true;
}

bool freezeLibraryHeader(ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip, const char* title,
                         XpLibraryHeader& hits) {
  auto* scratch = new (hits.scratch) LibraryHeader(title, hits);
  struct Header {
    LibraryHeader& owner;
    fui::Rect band;
    bool publish;
  } header{*scratch, scratch->prepareHeader(c, &frame.headerSample()), !frame.savedHeader()};
  const bool prepared = frame.captureHeader(
      [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
        auto& header = *static_cast<Header*>(p);
        RecordingUiTarget target(header.owner.textTarget, header.owner.renderer);
        header.owner.drawHeader(header.band, target, header.publish);
      },
      &header, c, clip);
  std::destroy_at(scratch);
  return prepared;
}
#endif
// Side clearance for the footer text in the panel's bottom corners.
static int bottomCornerClearance() {
  const auto& board = BoardConfig::ACTIVE;
  return board.bottomCornerRadius != 0 ? board.bottomCornerRadius : board.cornerRadius;
}

static_assert(sizeof(HalFile) <= sizeof(uintptr_t) * 4 && alignof(HalFile) <= alignof(uintptr_t));
const XpLibraryPhysical XP_LIBRARY_PHYSICAL{
    [](HalFile* f) { new (f) HalFile; },
    [](HalFile* f, uint8_t rejection) {
      if (rejection)
        LOG_INF("LIBIDX", "index rejected: %s",
                library::clixValidityName(static_cast<library::ClixValidity>(rejection)));
      if (f->isOpen()) f->close();
    },
    [](HalFile* f) { std::destroy_at(f); },
    [] { return SETTINGS.libraryUseMetadata != 0; },
    [](int16_t height) {
      refreshSharedUiThemeTokens(height);
      return bool(SETTINGS.libraryRecentOpenedOnly);
    },
    []() -> uint8_t {
      return mappedInputManager.isPressed(MappedInputManager::Button::Confirm) |
             (mappedInputManager.isPressed(MappedInputManager::Button::Back) << 1);
    },
    [](OptionPopup* popup, const char* title, const char* subject, const char* const* options, int count,
       int* selected) {
      popup->show(title, subject, options, count, 0, [selected](int choice) { *selected = choice; });
    },
    [](XpUiLibraryLayout* out) {
      auto& layout = *out;
      layout.theme.help_font = SMALL_FONT_ID;
      const auto& m = UITheme::getInstance().getMetrics();
      const auto& tokens = *sharedUiThemeCell().load(std::memory_order_acquire);
      const auto content = UITheme::getContentArea(renderer);
      layout.content = {static_cast<int16_t>(content.x), static_cast<int16_t>(content.y),
                        static_cast<int16_t>(content.width), static_cast<int16_t>(content.height)};
      layout.tabs = {layout.theme.screen,
                     layout.content,
                     layout.theme.body_font,
                     layout.theme.small_font,
                     static_cast<int16_t>(m.tabBarHeight),
                     static_cast<int16_t>(m.tabSpacing),
                     static_cast<int16_t>(m.contentSidePadding),
                     static_cast<int16_t>(std::max(1, m.headerUnderlineSize)),
                     static_cast<int16_t>(m.verticalSpacing),
                     m.tabPillFullSlot,
                     mappedInputManager.hasTouch(),
                     tokens.listRowRadius,
                     tokens.bodyText.bold,
                     {0, 0}};
      layout.hints_height = m.buttonHintsHeight;
      layout.corner = bottomCornerClearance();
    },
    [](char* out, const char* format, int selected, int count) { snprintf(out, 32, format, selected, count); },
    [](const char* name, int16_t* width) {
      const auto icon = UITheme::getFileIcon(name);
      *width = listIconFor(icon, 32).width;
      return static_cast<uint8_t>(icon);
    },
    []([[maybe_unused]] uint16_t first, [[maybe_unused]] const char* title) {
      LOG_DBG("LIB", "page first=%d title=%s", first, title);
    },
    []([[maybe_unused]] const XpLibraryStats* value, bool ok) {
      if (!ok) {
        LOG_ERR("LIB", "index build failed");
        return;
      }
      [[maybe_unused]] const auto& stats = *value;
      LOG_INF("LIB", "reconciled: %u unchanged, %u added, %u renamed, %u removed, %u enriched (%u dup, %u unreadable)",
              static_cast<unsigned>(stats.unchanged), static_cast<unsigned>(stats.added),
              static_cast<unsigned>(stats.renamed), static_cast<unsigned>(stats.removed),
              static_cast<unsigned>(stats.enriched), static_cast<unsigned>(stats.duplicates),
              static_cast<unsigned>(stats.unreadable));
      if (stats.dedup_degraded) LOG_ERR("LIB", "rebuild completed without duplicate detection");
    },
#if !FREEINK_BAND_ONLY
    [](const XpUiCommand* c, XpUiRect clip, const char* text, XpLibraryHeader* hits) {
      const auto& r = c->rect;
      const auto h = c->resource;
      auto target = makeUiTarget(renderer);
      if (h == XP_UI_LIBRARY_HEADER) {
        auto* scratch = new (hits->scratch) LibraryHeader(text, *hits);
        scratch->paintHeader(*c);
        std::destroy_at(scratch);
        return;
      }
      if (h > XP_UI_LIBRARY_HELP && h <= XP_UI_LIBRARY_HELP + 4) {
        GUI.drawHelpText(renderer, Rect{r.x, r.y, r.w, r.h}, text);
        return;
      }
      if (c->kind == XP_UI_BITMAP || h == XP_UI_LIBRARY_UP || h == XP_UI_LIBRARY_DOWN) {
        const auto previous = renderer.getClipRect();
        renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
        const auto ink = fui::Paint::solid(c->paint == 1 ? fui::Color::White : fui::Color::Black);
        if (h == XP_UI_LIBRARY_UP || h == XP_UI_LIBRARY_DOWN) {
          const bool down = h == XP_UI_LIBRARY_DOWN;
          if (down)
            target.triangle({r.x, r.y}, {static_cast<int16_t>(r.x + 6), r.y},
                            {static_cast<int16_t>(r.x + 3), static_cast<int16_t>(r.y + 6)}, ink);
          else
            target.triangle({static_cast<int16_t>(r.x + 3), r.y}, {r.x, static_cast<int16_t>(r.y + 6)},
                            {static_cast<int16_t>(r.x + 6), static_cast<int16_t>(r.y + 6)}, ink);
        } else {
          const auto icon = h == XP_UI_READER_DELETE_ICON ? fui::bitmapFromIcon(icon_trash_2_24)
                                                          : listIconFor(static_cast<UIIcon>(*text), 32);
          target.bitmap({r.x, r.y, r.w, r.h}, icon, fui::BitmapMode::Contain, ink);
        }
        renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
      } else
        renderer.drawUiText(*c, clip, text);
    },
#endif
};
