#include "RustAppResources.h"

#include <Bitmap.h>
#include <BoardConfig.h>
#include <Epub.h>
#include <FreeInkUIGfxRenderer.h>
#include <GfxRenderer.h>
#include <HalDisplay.h>
#include <HalMemory.h>
#include <HalStorage.h>
#include <I18n.h>
#include <LibraryBuilder.h>
#include <LibraryIndexFile.h>
#include <Logging.h>
#include <Memory.h>
#include <Txt.h>
#include <Xtc.h>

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
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3

#include "components/ListBandPresentation.h"
#endif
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

namespace {
XpAppText text(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.c_str()), value.size()}; }
XpAppText text(const char* value) { return {reinterpret_cast<const uint8_t*>(value), value ? strlen(value) : 0}; }
// Resource text is owned and NUL-terminated by Rust before layout or painting.
const char* cstr(XpAppText value) {
  if (!value.len) return "";
  assert(value.data && value.data[value.len] == 0);
  return reinterpret_cast<const char*>(value.data);
}
std::string owned(XpAppText value) {
  return value.len ? std::string(reinterpret_cast<const char*>(value.data), value.len) : std::string();
}
Rect rect(XpUiRect r) { return Rect(r.x, r.y, r.w, r.h); }
XpUiRect rect(Rect r) {
  return {static_cast<int16_t>(r.x), static_cast<int16_t>(r.y), static_cast<int16_t>(r.width),
          static_cast<int16_t>(r.height)};
}

struct LibraryReader {
  library::LibraryIndexFile index;
  library::ClixRecord record;
  std::string path;
  uint32_t row = UINT32_MAX;
};
using BookReader = std::variant<Epub, Xtc>;
struct BitmapReader {
  HalFile file;
  Bitmap bitmap{file};
  bool parsed = false;
};
struct AppTarget {
  GfxRenderer& renderer;
  const void* const fonts;
  GfxRenderer* operator->() const { return &renderer; }
  GfxRenderer& operator*() const { return renderer; }
};
}  // namespace

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern "C" bool xp_native_home_thumbnail_rows(void* object, int32_t top, int32_t screenHeight, void* context,
                                              void (*consume)(void*, int32_t, const uint8_t*)) {
  const Bitmap& bitmap = static_cast<BitmapReader*>(object)->bitmap;
  const size_t packed = (static_cast<size_t>(bitmap.getWidth()) + 3) / 4;
  const size_t rowBytes = bitmap.getRowBytes();
  if (rowBytes > SIZE_MAX - packed) return false;
  auto row = makeUniqueNoThrow<uint8_t[]>(packed + rowBytes);
  if (!row) return false;
  for (int i = 0; i < bitmap.getHeight(); ++i) {
    const int y = top + (bitmap.isTopDown() ? i : bitmap.getHeight() - 1 - i);
    // Match drawBitmap's bottom-up clipping and drawBitmap1Bit's sequential scan.
    if (y >= screenHeight && bitmap.isTopDown() && !bitmap.is1Bit()) break;
    if (bitmap.readNextRow(row.get(), row.get() + packed) != BmpReaderError::Ok) return false;
    if (y < screenHeight || bitmap.is1Bit()) consume(context, y, row.get());
  }
  return true;
}
#endif

// Home only reads a cache, never starts a build or loads a stylesheet. The
// general destructors also handle writers, borrowed books and live Rust CSS.
// Bind every field here so changes to the facade layout require a review.
struct HomeBookStorage {
  static void release(xtc::RustXtcParser* parser) {
    auto& [file, owner] = *parser;
    std::destroy_at(&file);
    ::operator delete(parser);
  }

  static void* xtcStorage(void* releaseParser, void** owner, const void** leaves) {
    if (releaseParser) {
      release(static_cast<xtc::RustXtcParser*>(releaseParser));
      return nullptr;
    }
    auto parser = makeUniqueNoThrow<xtc::RustXtcParser>(xtc::RustXtcParser::Uninitialized{});
    if (parser) {
      *owner = &parser->owner;
      *leaves = &xtc::RustXtcParser::progressLeaves;
    } else {
      LOG_ERR("HOME", "OOM: XTC progress parser (%u bytes)", static_cast<unsigned>(sizeof(*parser)));
    }
    return parser.release();
  }

  static void release(BookMetadataCache* metadata) {
    auto& [path, lut, spineCount, tocCount, loaded, writer, book, spine, toc, output, starts, size, first, window,
           fields] = *metadata;
    assert(!writer && !output);
    std::destroy_at(&fields);
    std::destroy_at(&starts);
    std::destroy_at(&toc);
    std::destroy_at(&spine);
    std::destroy_at(&book);
    std::destroy_at(&path);
    ::operator delete(metadata);
  }

  static void* close(void* object, uint8_t stage) {
    auto* book = static_cast<BookReader*>(object);
    if (auto* xtc = std::get_if<Xtc>(book)) {
      auto& [path, cache, parser, loaded] = *xtc;
      if (stage == XP_APP_BOOK_TAKE_XTC) return parser ? &parser->owner : nullptr;
      assert(stage == XP_APP_BOOK_RELEASE);
      if (parser) release(parser.release());
      std::destroy_at(&cache);
      std::destroy_at(&path);
    } else {
      auto& [borrowed, ncx, nav, path, base, cache, metadata, css, files, decryptor, error] = std::get<Epub>(*book);
      assert(!borrowed);
      switch (stage) {
        case XP_APP_BOOK_TAKE_CSS:
          std::destroy_at(&error);
          std::destroy_at(&decryptor);
          std::destroy_at(&files);
          return css ? std::exchange(css->handle, nullptr) : nullptr;
        case XP_APP_BOOK_TAKE_WRITER:
          if (auto* parser = css.release()) {
            auto& [handle, folder] = *parser;
            std::destroy_at(&folder);
            ::operator delete(parser);
          }
          return metadata ? std::exchange(metadata->build, nullptr) : nullptr;
        case XP_APP_BOOK_RELEASE:
          if (metadata) release(metadata.release());
          std::destroy_at(&cache);
          std::destroy_at(&base);
          std::destroy_at(&path);
          std::destroy_at(&nav);
          std::destroy_at(&ncx);
          break;
        default:
          return nullptr;
      }
    }
    ::operator delete(book);
    return nullptr;
  }
};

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
      .xtc_storage = HomeBookStorage::xtcStorage,
      .library_open = []() -> void* {
        auto reader = makeUniqueNoThrow<LibraryReader>();
        if (!reader) return nullptr;
        reader->index.open(library::libraryIndexPath());
        return reader.release();
      },
      .library_count = [](void* object) -> uint32_t {
        const auto& reader = *static_cast<LibraryReader*>(object);
        return reader.index.isOpen() ? reader.index.bookCount() : UINT32_MAX;
      },
      .library_row = [](void* object, uint32_t row, uint8_t metadata, XpAppBookSink sink, void* context) -> uint8_t {
        auto& reader = *static_cast<LibraryReader*>(object);
        if (row >= reader.index.bookCount()) return 0;
        if (!metadata) {
          reader.row = UINT32_MAX;
          if (!reader.index.readRecord(reader.index.ordinalForRow(library::SortOrder::RecentDesc, row),
                                       reader.record) ||
              !reader.index.readPath(reader.record, reader.path))
            return 0;
          reader.row = row;
          const XpAppBook view{text(reader.path), {}, {}, {}};
          return sink(context, &view);
        }
        if (metadata != 1 || row != reader.row) return 2;
        std::string title;
        std::string author;
        if (!reader.index.readTitle(reader.record, title) && !reader.index.readName(reader.record, title)) return 0;
        reader.index.readAuthor(reader.record, author);
        if (reader.index.ioFailed()) return 2;
        const XpAppBook view{{}, text(title), text(author), {}};
        return sink(context, &view);
      },
      .library_close = [](void* object) { delete static_cast<LibraryReader*>(object); },
      .library_rebuild = [](uint8_t metadata) -> uint8_t {
        library::BuildStats stats;
        return library::buildLibraryIndex("/", stats, metadata != 0);
      },
      .book_open = [](XpAppBookKind kind, XpAppText path) -> void* {
        switch (kind) {
          case XP_APP_BOOK_REFLOWABLE:
            return makeUniqueNoThrow<BookReader>(std::in_place_type<Epub>, owned(path), "/.crosspoint").release();
          case XP_APP_BOOK_XTC:
            return makeUniqueNoThrow<BookReader>(std::in_place_type<Xtc>, owned(path), "/.crosspoint").release();
          default:
            return nullptr;
        }
      },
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
      .book_load = [](void* object, uint8_t buildMissing, uint8_t skipCss) -> uint8_t {
        auto& book = *static_cast<BookReader*>(object);
        if (auto* epub = std::get_if<Epub>(&book)) {
          if (buildMissing || !skipCss) return false;
          return epub->load(false, true);
        }
        return std::get<Xtc>(book).load();
      },
      .book_generate_thumb = [](void* object, int32_t height) -> uint8_t {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
        if (display.usesBandPath()) {
          bool outOfMemory = false;
          if (std::visit([&](auto& book) { return book.generateThumbBmp(height, &outOfMemory); },
                         *static_cast<BookReader*>(object)))
            return XP_APP_THUMB_SAVED;
          return outOfMemory ? XP_APP_THUMB_NO_MEMORY : XP_APP_THUMB_FAILED;
        }
#endif
        return std::visit([&](auto& book) { return book.generateThumbBmp(height); }, *static_cast<BookReader*>(object));
      },
      .book_generate_thumb_from_source = [](void* object, int32_t height) -> uint8_t {
        auto* book = std::get_if<Epub>(static_cast<BookReader*>(object));
        bool outOfMemory = false;
        if (book && book->generateThumbBmpFromSource(height, &outOfMemory)) return XP_APP_THUMB_SAVED;
        return outOfMemory ? XP_APP_THUMB_NO_MEMORY : XP_APP_THUMB_FAILED;
      },
      .book_close = HomeBookStorage::close,
      .path_exists = [](XpAppText path) -> uint8_t { return Storage.exists(cstr(path)); },
      .thumbnail_path = [](XpAppText base, int32_t height, XpAppTextSink sink, void* context) -> uint8_t {
        const auto path = UITheme::getCoverThumbPath(owned(base), height);
        return sink(context, text(path));
      },
      .bitmap_open = [](XpAppText path) -> void* {
        auto reader = makeUniqueNoThrow<BitmapReader>();
        if (!reader || !Storage.openFileForRead("HOME", cstr(path), reader->file)) return nullptr;
        reader->parsed = reader->bitmap.parseHeaders() == BmpReaderError::Ok;
        return reader.release();
      },
      .bitmap_info = [](void* object) -> XpAppBitmapInfo {
        const auto& reader = *static_cast<BitmapReader*>(object);
        return {reader.bitmap.getWidth(), reader.bitmap.getHeight(), static_cast<uint8_t>(reader.parsed)};
      },
      .bitmap_draw = [](void* object, XpUiRect bounds, int32_t shift) -> uint8_t {
        const auto& reader = *static_cast<BitmapReader*>(object);
        return reader.parsed && GUI.drawCoverThumbFill(*target, reader.bitmap, rect(bounds), shift);
      },
      .bitmap_close = [](void* object) { delete static_cast<BitmapReader*>(object); },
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
#ifdef XP_APP_TEST
      .translate = [](uint16_t id) -> XpAppText { return text(I18N.get(static_cast<StrId>(id))); },
#else
      .language = []() -> uint8_t { return static_cast<uint8_t>(I18N.getLanguage()); },
#endif
      .header_draw =
          [](XpUiRect bounds, XpAppText title) {
            GUI.drawHeader(*target, rect(bounds), title.data ? cstr(title) : nullptr, nullptr, false);
          },
      .footer_draw =
          [](const XpAppText* labels) {
            const auto mappedLabels =
                mapped->mapLabels(cstr(labels[0]), cstr(labels[1]), cstr(labels[2]), cstr(labels[3]));
            GUI.drawButtonHints(*target, mappedLabels.btn1, mappedLabels.btn2, mappedLabels.btn3, mappedLabels.btn4);
          },
      .placeholder_draw = [](XpUiRect bounds) { GUI.drawCoverPlaceholder(*target, rect(bounds)); },
#ifdef XP_APP_TEST
      .popup_draw = [](XpAppText message) -> XpUiRect { return rect(GUI.drawPopup(*target, cstr(message))); },
      .popup_progress = [](XpUiRect bounds, int32_t percent) { GUI.fillPopupProgress(*target, rect(bounds), percent); },
#else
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
#endif
      .icon_draw =
          [](uint8_t icon, XpUiRect bounds) {
            static constexpr const uint8_t* icons[] = {BookIcon,     FolderIcon,    LibraryIcon, BlocksIcon,
                                                       TransferIcon, Settings2Icon, CoverIcon};
            if (icon < sizeof(icons) / sizeof(icons[0])) target->drawIcon(icons[icon], bounds.x, bounds.y, bounds.w);
          },
      .text_draw =
          [](const XpUiCommand* command, XpUiRect clip, XpAppText value) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
            if (command->kind == XP_UI_TEXT_HANDLE && command->max_lines == 1 && command->style <= 1) {
              if (const auto line =
                      UiPlanMetrics::fitTitle(*target, command->font, cstr(value), command->rect.w, command->style))
                return target->drawUiText(*command, clip, line.get());
            }
#endif
            target->drawUiText(*command, clip, cstr(value));
          },
#ifdef XP_APP_TEST
      .text_width = [](XpAppText value, int32_t font, uint8_t style) -> int32_t {
        return target->getTextWidth(font, cstr(value), static_cast<EpdFontFamily::Style>(style));
      },
      .line_height = [](int32_t font) -> int32_t { return target->getLineHeight(font); },
#endif
      .text_wrap = [](XpAppText value, XpAppTextLayout layout, XpAppTextSink sink, void* context) -> uint8_t {
        const auto lines = target->wrappedText(layout.font, cstr(value), layout.width, layout.lines,
                                               static_cast<EpdFontFamily::Style>(layout.style));
        for (const auto& line : lines) {
          // cppcheck-suppress useStlAlgorithm // The raw loop keeps the firmware smaller than std::all_of.
          if (!sink(context, text(line))) return 0;
        }
        return 1;
      },
      .text_truncate = [](XpAppText value, XpAppTextLayout layout, XpAppTextSink sink, void* context) -> uint8_t {
        const auto line = target->truncatedText(layout.font, cstr(value), layout.width,
                                                static_cast<EpdFontFamily::Style>(layout.style));
        return sink(context, text(line));
      },
      .text_box_height = [](XpAppText value, XpAppTextLayout layout) -> int32_t {
        freeink::ui::GfxRendererTarget textTarget(*target);
        textTarget.setFont(0, layout.font);
        freeink::ui::TextStyle style;
        style.maxLines = layout.lines;
        style.bold = (layout.style & EpdFontFamily::BOLD) != 0;
        return freeink::ui::measureWrappedText(textTarget, cstr(value), style, layout.width).height;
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
      .rounded_mask =
          [](XpUiRect bounds, uint8_t radius, uint8_t paint) {
            const auto color = paint == 2 ? Color::LightGray : (paint == 1 ? Color::White : Color::Black);
            target->maskRoundedRectOutsideCorners(bounds.x, bounds.y, bounds.w, bounds.h, radius, color);
          },
      .polygon_draw =
          [](const XpAppPoint* points, uint8_t count, uint8_t paint) {
            if (count > 5) return;
            int xs[5];
            int ys[5];
            for (uint8_t i = 0; i < count; ++i) {
              xs[i] = points[i].x;
              ys[i] = points[i].y;
            }
            // cppcheck-suppress uninitvar // fillPolygon reads only the count initialized elements.
            target->fillPolygon(xs, ys, count, paint != 1);
          },
#ifdef XP_APP_TEST
      .paint_scene = [](const XpUiScene* scene, const XpUiPaint* paint) -> uint8_t {
        return target->drawUiScene(*scene, paint);
      },
#endif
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
