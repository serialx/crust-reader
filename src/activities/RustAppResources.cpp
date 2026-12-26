#include "RustAppResources.h"

#include <BoardConfig.h>
#include <Epub.h>
#include <GfxRenderer.h>
#include <HalDisplay.h>
#include <HalMemory.h>
#include <xp_source_cover.h>
#if XP_UI_PREPARED_TEXT
#include <PreparedScreenText.h>
#endif
#include <HalStorage.h>
#include <I18n.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <Memory.h>
#include <Txt.h>
#include <Xtc.h>
#include <xp_button_hints.h>
#include <xp_xtc_image.h>

#include <algorithm>
#include <cassert>
#include <cstdlib>
#include <cstring>
#include <string>
#include <utility>
#include <variant>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "OpdsServerStore.h"
#include "activities/reader/RustReaderDrawing.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/icons/blocks.h"
#include "components/icons/book.h"
#include "components/icons/cover.h"
#include "components/icons/folder.h"
#include "components/icons/library.h"
#include "components/icons/settings2.h"
#include "components/icons/transfer.h"
#include "fontIds.h"
#include "images/Logo120.h"
#include "util/ScreenshotUtil.h"

// Borrow only the active theme and button settings under the render lock.
static void sampleButtonHints(const void* native, XpButtonHintFacts* out) {
  *out = {};
  out->height = UITheme::getInstance().getMetrics().buttonHintsHeight;
  if (!out->height) return;
  out->regular = UI_10_FONT_ID;
  out->small = SMALL_FONT_ID;
  out->theme = GUI.homeThemeKind();
  const auto buttons = MappedInputManager::frontButtonsInPhysicalOrder();
  std::copy(buttons.begin(), buttons.end(), out->buttons);
  const auto& settings = SETTINGS;
  out->roles[0] = settings.frontButtonBack;
  out->roles[1] = settings.frontButtonConfirm;
  out->roles[2] = settings.frontButtonLeft;
  out->roles[3] = settings.frontButtonRight;
  out->follow = settings.frontButtonFollowOrientation;
#if XP_UI_PREPARED_TEXT
  const auto* renderer = static_cast<const GfxRenderer*>(native);
  out->prepared = PreparedScreenText::preparingOrReplaying(*renderer);
  out->replaying = PreparedScreenText::replaying(*renderer);
#endif
}
extern "C" const XpButtonHints XP_BUTTON_HINTS{sampleButtonHints};

namespace {
XpAppText text(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.c_str()), value.size()}; }
// Resource text is owned and NUL-terminated by Rust before layout or painting.
const char* cstr(XpAppText value) {
  if (!value.len) return "";
  assert(value.data && value.data[value.len] == 0);
  return reinterpret_cast<const char*>(value.data);
}
std::string owned(XpAppText value) {
  return value.len ? std::string(reinterpret_cast<const char*>(value.data), value.len) : std::string();
}
XpUiRect rect(Rect r) {
  return {static_cast<int16_t>(r.x), static_cast<int16_t>(r.y), static_cast<int16_t>(r.width),
          static_cast<int16_t>(r.height)};
}

using BookReader = std::variant<Epub, Xtc>;
struct AppTarget {
  GfxRenderer& renderer;
  const void* const fonts;
  GfxRenderer* operator->() const { return &renderer; }
  GfxRenderer& operator*() const { return renderer; }
};
}  // namespace

Epub& sourcecover::book(void* object) { return std::get<Epub>(*static_cast<BookReader*>(object)); }

bool sourcecover::usesBands() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  return display.usesBandPath();
#else
  return false;
#endif
}

// Home only reads a cache, never starts a build or loads a stylesheet. The
// general destructors also handle writers, borrowed books and live Rust CSS.
// Bind every field here so changes to the facade layout require a review.
struct HomeBookStorage {
  static void release(xtc::RustXtcParser* parser) {
    auto& [file, owner] = *parser;
    std::destroy_at(&file);
    ::operator delete(parser);
  }

  static void* xtcStorage(void** owner, const void** leaves) {
    auto parser = makeUniqueNoThrow<xtc::RustXtcParser>(xtc::RustXtcParser::Uninitialized{});
    if (parser) {
      *owner = &parser->owner;
      static const XpHomeXtcLeaves home{
          .parser = &xtc::RustXtcParser::progressLeaves, .image = &xtcImageLeaves, .retry_oom = sourcecover::usesBands};
      *leaves = &home;
    } else {
      LOG_ERR("HOME", "OOM: XTC parser (%u bytes)", static_cast<unsigned>(sizeof(*parser)));
    }
    return parser.release();
  }

  static void close(void* object) {
    auto* book = static_cast<BookReader*>(object);
    if (auto* xtc = std::get_if<Xtc>(book)) {
      auto& [path, cache, parser, loaded] = *xtc;
      assert(!parser);
      std::destroy_at(&cache);
      std::destroy_at(&path);
    } else {
      auto& [borrowed, ncx, nav, path, base, cache, metadata, css, files, decryptor, error] = std::get<Epub>(*book);
      assert(!borrowed && !metadata && !css);
      std::destroy_at(&error);
      std::destroy_at(&decryptor);
      std::destroy_at(&files);
      std::destroy_at(&cache);
      std::destroy_at(&base);
      std::destroy_at(&path);
      std::destroy_at(&nav);
      std::destroy_at(&ncx);
    }
    ::operator delete(book);
  }
};

// The application and the presentation source share main.cpp's renderer.
extern GfxRenderer renderer;

extern "C" void xp_home_mask(XpUiRect r, uint8_t radius, uint8_t color) {
  static_assert(Color::LightGray == 5);
  renderer.maskRoundedRectOutsideCorners(r.x, r.y, r.w, r.h, radius, static_cast<Color>(color));
}
extern "C" void xp_home_ribbon(const int* xs, const int* ys, bool ink) { renderer.fillPolygon(xs, ys, 5, ink); }
extern "C" void* xp_home_parser(void** owner, const void** leaves) {
  return HomeBookStorage::xtcStorage(owner, leaves);
}
extern "C" void xp_home_release_parser(void* parser) {
  HomeBookStorage::release(static_cast<xtc::RustXtcParser*>(parser));
}
struct HomeIdentity {
  uint64_t hash;
  uint64_t size;
  uint32_t modified;
  bool identified;
};

extern "C" void* xp_home_epub(XpAppText path, HomeIdentity* identity) {
  auto book = makeUniqueNoThrow<BookReader>(std::in_place_type<Epub>, owned(path));
  if (!book) return nullptr;
  const auto& name = std::get<Epub>(*book).getPath();
  HalFile source = Storage.open(name.c_str());
  if (source) {
    identity->size = source.fileSize64();
    identity->modified = source.modificationTime();
    identity->identified = true;
  } else {
    LOG_ERR("EBP", "Could not open book to identify cache: %s", name.c_str());
  }
  identity->hash = std::hash<std::string>{}(name);
  return book.release();
}

extern "C" void xp_home_cache(void* object, const char* cache) { sourcecover::book(object).setCachePath(cache); }

extern "C" void* xp_home_xtc(XpAppText path) {
  return makeUniqueNoThrow<BookReader>(std::in_place_type<Xtc>, owned(path), "/.crosspoint").release();
}
extern "C" void* xp_home_index() {
  auto file = makeUniqueNoThrow<HalFile>();
  if (!file) return nullptr;
  Storage.openFileForRead("LIBIDX", library::libraryIndexPath(), *file);
  return file.release();
}
// cppcheck-suppress constParameterPointer // Match Rust's *mut c_void in app/home_platform.rs:24.
extern "C" bool xp_home_is_open(HalFile* file) { return file->isOpen(); }
extern "C" uint64_t xp_home_size(HalFile* file) { return file->fileSize64(); }
extern "C" bool xp_home_seek(HalFile* file, uint32_t at) { return file->seekSet(at); }
extern "C" int xp_home_read(HalFile* file, uint8_t* bytes, size_t len) { return file->read(bytes, len); }
extern "C" void xp_home_rejected(uint8_t rejection) {
  LOG_INF("LIBIDX", "index rejected: %s", library::clixValidityName(static_cast<library::ClixValidity>(rejection)));
}
extern "C" void xp_home_close(HalFile* file) { delete file; }

const XpAppResources& rustAppResources(GfxRenderer& renderer, MappedInputManager& input) {
  static const AppTarget target{renderer, renderer.getFontMap().raw()};
  static MappedInputManager* const mapped = &input;
  static const XpAppResources resources{
      .settings_snapshot = []() -> XpAppHomeSettings {
        return {static_cast<uint8_t>(SETTINGS.pluginsEnabled != 0), static_cast<uint8_t>(OPDS_STORE.hasServers()),
                static_cast<uint8_t>(SETTINGS.libraryUseMetadata != 0),
                static_cast<uint8_t>(UITheme::getInstance().hasCoverGridHome())};
      },
      .recent_missing = [](XpAppText path) -> uint8_t { return !Storage.exists(cstr(path)); },
      .opds_count = []() -> uint32_t { return OPDS_STORE.getServers().size(); },
      .book_cache = [](void* object, uint8_t* checkCompanion) -> XpAppText {
        auto& book = *static_cast<BookReader*>(object);
        *checkCompanion = 0;
        if (const auto* epub = std::get_if<Epub>(&book)) {
#ifdef BOARD_HAS_PSRAM
          *checkCompanion = Txt::isTxtOrMd(epub->getPath());
#endif
          return text(epub->getCachePath());
        }
        return text(std::get<Xtc>(book).getCachePath());
      },
      .book_close = HomeBookStorage::close,
      .path_exists = [](XpAppText path) -> uint8_t { return Storage.exists(cstr(path)); },
      .thumbnail_path = [](XpAppText base, int32_t height, XpAppTextSink sink, void* context) -> uint8_t {
        const auto path = UITheme::getCoverThumbPath(owned(base), height);
        return sink(context, text(path));
      },
      .theme_snapshot =
          [](XpAppTheme* theme, XpUiUtilityFacts* utility) {
            if (utility) {
              sampleUtilityFacts(*target, *mapped, *utility);
              return;
            }
            const auto& m = UITheme::getInstance().getMetrics();
            const auto& board = BoardConfig::ACTIVE;
            const auto fonts = uiScaleSpec();
            *theme = {};
            theme->screen = {0, 0, static_cast<int16_t>(target->getScreenWidth()),
                             static_cast<int16_t>(target->getScreenHeight())};
            theme->content = rect(UITheme::getContentArea(*target));
            theme->safe = rect(UITheme::getInstance().getScreenSafeArea(*target, true));
            theme->title_font = fonts.titleFontId;
            theme->small_font = fonts.smallFontId;
            theme->tiny_font = SMALL_FONT_ID;
            theme->body_font = fonts.bodyFontId;
            theme->top_padding = m.topPadding;
            theme->header_height = m.headerHeight;
            theme->home_top = m.homeTopPadding;
            theme->tile_height = m.homeCoverTileHeight;
            theme->cover_height = m.homeCoverHeight;
            theme->side_padding = m.contentSidePadding;
            theme->spacing = m.verticalSpacing;
            theme->menu_top = m.homeMenuTopOffset;
            theme->menu_height = m.menuRowHeight;
            theme->menu_gap = m.menuSpacing;
            theme->hints_height = m.buttonHintsHeight;
            theme->scroll_width = m.scrollBarWidth;
            theme->scroll_offset = m.scrollBarRightOffset;
            theme->header_side = m.headerSidePadding;
            theme->battery_height = m.batteryBarHeight;
            theme->corner = board.cornerRadius;
            theme->tab_height = m.coverGridTabBarHeight;
            theme->tab_height_pct = board.tabBarHeightPct;
            theme->tab_width_pct = board.tabBarWidthPct;
            theme->tab_offset = board.tabBarOffsetY;
            theme->theme = GUI.homeThemeKind();
            theme->continue_in_menu = m.homeContinueReadingInMenu;
            theme->columns = m.homeRecentBooksCount;
            theme->touch = BoardConfig::hasTouch();
            theme->body_bold = m.listTitleBold;
            theme->inverted = display.isInverted();
          },
      .language = []() -> uint8_t { return static_cast<uint8_t>(I18N.getLanguage()); },
      .popup_facts =
          [](XpAppPopupFacts* out) {
            const auto& m = UITheme::getInstance().getMetrics();
            *out = {};
            out->layout.screen = {0, 0, static_cast<int16_t>(target->getScreenWidth()),
                                  static_cast<int16_t>(target->getScreenHeight())};
            out->layout.font = UI_12_FONT_ID;
            out->layout.margin_x = m.popupMarginX;
            out->layout.margin_y = m.popupMarginY;
            out->layout.frame = m.popupFrameThickness;
            out->layout.radius = m.popupCornerRadius;
            out->layout.text_y = m.popupTextBaselineOffsetY;
            out->layout.top_ratio = m.popupTopOffsetRatio;
            out->layout.bold = m.popupTextBold;
            out->layout.inverted = m.popupTextInverted;
            out->progress_height = m.popupProgressBarHeight;
            out->progress_outline = m.popupProgressDrawOutline;
            out->progress_clamp = m.popupProgressClampPercent;
            out->progress_fill_black = m.popupProgressFillInverted;
            out->progress_outline_black = m.popupProgressOutlineInverted;
          },
      .icon_draw =
          [](uint8_t icon, XpUiRect bounds) {
            static constexpr const uint8_t* icons[] = {BookIcon,     FolderIcon,    LibraryIcon, BlocksIcon,
                                                       TransferIcon, Settings2Icon, CoverIcon};
#if !FREEINK_BAND_ONLY || (defined(XP_FBF_COMPARE) && XP_FBF_COMPARE)
            if (icon == 7) target->drawImage(Logo120, bounds.x, bounds.y, bounds.w, bounds.h);
#endif
            if (icon < sizeof(icons) / sizeof(icons[0])) target->drawIcon(icons[icon], bounds.x, bounds.y, bounds.w);
          },
      .region_size = [](XpUiRect bounds) -> size_t {
        return target->getRegionByteSize(bounds.x, bounds.y, bounds.w, bounds.h);
      },
      .region_read = [](XpUiRect bounds, uint8_t* data, size_t capacity) -> uint8_t {
        return target->copyRegionToBuffer(bounds.x, bounds.y, bounds.w, bounds.h, data, capacity);
      },
      .region_write = [](XpUiRect bounds, const uint8_t* data, size_t capacity) -> uint8_t {
        return target->copyBufferToRegion(bounds.x, bounds.y, bounds.w, bounds.h, data, capacity);
      },
      .refresh =
          [](uint8_t refresh) {
            switch (refresh) {
              case XP_UI_FAST:
                target->displayBuffer(HalDisplay::FAST_REFRESH);
                break;
              case XP_UI_HALF:
                target->displayBuffer(HalDisplay::HALF_REFRESH);
                break;
              case XP_UI_FULL:
                target->displayBuffer(HalDisplay::FULL_REFRESH);
                break;
              default:
                break;
            }
          },
      .screenshot_file = ScreenshotUtil::withFile,
      .screenshot_write = ScreenshotUtil::write,
      .screenshot_paint = ScreenshotUtil::paint,
#if !FREEINK_BAND_ONLY
      .screenshot_feedback = ScreenshotUtil::withFeedback,
      .screenshot_restore = ScreenshotUtil::restore,
#endif
      .buffer_allocate = [](XpAppMemoryDomain domain, size_t bytes) -> uint8_t* {
        switch (domain) {
          case XP_APP_MEMORY_DEFAULT:
            return static_cast<uint8_t*>(malloc(bytes));
          case XP_APP_MEMORY_PSRAM_ONLY:
            return HalMemory::allocatePsram(bytes).release();
          default:
            return nullptr;
        }
      },
      .buffer_release =
          [](XpAppMemoryDomain domain, uint8_t* data) {
            switch (domain) {
              case XP_APP_MEMORY_DEFAULT:
                free(data);
                break;
              case XP_APP_MEMORY_PSRAM_ONLY:
                HalMemory::PsramDeleter{}(data);
                break;
              default:
                break;
            }
          },
      .font_owner = &target.fonts,
  };
  return resources;
}
