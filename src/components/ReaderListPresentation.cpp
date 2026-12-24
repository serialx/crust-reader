#include "ReaderListPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <I18n.h>
#include <Memory.h>
#include <xp_library_physical.h>
#include <xp_ui_home.h>
#include <xp_ui_reader_chrome.h>

#include "NavigationList.h"
#include "SleepListSource.h"
#include "UITheme.h"
#include "UiAppHelpers.h"
#include "fontIds.h"

bool describeLibraryLeaf(const XpUiCommand&, const char*, SleepListLeaf&);
bool freezeLibraryHeader(ListBandPresentation&, const XpUiCommand&, XpUiRect, const char*, XpLibraryHeader&);
extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
// XpReaderListResources kind outside the reader screen range.
constexpr uint8_t LIBRARY = 0xfe;
constexpr uint8_t FILES = 0xff;
constexpr uint32_t intervalResource = 0x40000000;
constexpr uint32_t intervalFooter = intervalResource | 1001;
using Receipt = ListBandPresentation::Receipt;
using Delivery = XpReaderListDelivery;
// The start of the Rust record. Rust owns everything behind the kind, including the
// commands and the labels.
struct ReaderRecord {
  Receipt receipt;
  uint8_t kind;
};
static_assert(offsetof(ReaderRecord, receipt) == 0 && offsetof(ReaderRecord, kind) == XP_READER_LIST_KIND);
static_assert(sizeof(Delivery) == 32);
// xp_native_simple_band_prepare tells a direct loan from a preparation by its length.
static_assert(sizeof(XpReaderListResources) != sizeof(Delivery));
using Bindings = XpReaderListLabels;
const char* label(const Bindings& b, uint32_t handle) { return b.text(b.owner, handle); }
// These headers use the rectangle of the theme and not that of their command.
constexpr bool themeHeader(uint8_t kind) { return kind == XP_UI_READER_MENU || kind == XP_UI_READER_CHAPTERS; }

bool describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  const auto& b = *static_cast<const Bindings*>(raw);
  if (b.kind == LIBRARY) {
    if (c.resource == XP_UI_LIBRARY_FOOTER) {
      leaf.kind = SleepListLeaf::Kind::Footer;
      for (unsigned i = 0; i < 4; ++i) leaf.labels[i] = label(b, 0x80000120u + i);
    } else if (c.kind == XP_UI_BITMAP) {
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = c.resource == XP_UI_READER_DELETE_ICON ? freeink::ui::bitmapFromIcon(icon_trash_2_24)
                                                         : listIconFor(static_cast<UIIcon>(*label(b, c.resource)), 32);
    } else {
      const auto* text = label(b, c.resource);
      if (!describeLibraryLeaf(c, text, leaf) && !text) return false;
    }
    return true;
  }
  if (b.kind == FILES) {
    if (c.resource >= XP_UI_FILE_HEADER_FOLDER && c.resource <= XP_UI_FILE_HEADER_PICKER) {
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.back = true;
    } else if (c.resource == XP_UI_FILE_FOOTER) {
      leaf.kind = SleepListLeaf::Kind::Footer;
      for (unsigned i = 0; i < 4; ++i) leaf.labels[i] = label(b, 0x80000120u + i);
      return true;
    } else if (c.kind == XP_UI_BITMAP) {
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = c.resource == XP_UI_READER_DELETE_ICON ? freeink::ui::bitmapFromIcon(icon_trash_2_24)
                                                         : listIconFor(UITheme::getFileIcon(label(b, c.resource)));
      return true;
    }
    leaf.labels[0] = label(b, c.resource);
    return leaf.labels[0] != nullptr;
  }
  if (c.resource == XP_UI_READER_HEADER) {
    leaf.kind = SleepListLeaf::Kind::Custom;
    leaf.iconId = b.kind;
    leaf.labels[0] = label(b, c.resource);
    leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                     const SleepListLeaf& header) {
      return frame.screenHeader(c, clip, header.labels[0], nullptr, true, nullptr, nullptr, themeHeader(header.iconId));
    };
    return leaf.labels[0] != nullptr;
  }
  if (c.resource == (intervalResource | 41)) {
    leaf.kind = SleepListLeaf::Kind::Icon;
    leaf.icon = freeink::ui::lucideDeleteIcon28();
    return true;
  }
  const bool keypad = c.resource == (intervalResource | 42);
  if (keypad || c.resource == XP_UI_READER_FOOTER || c.resource == intervalFooter) {
    const bool interval = c.resource == intervalFooter;
    const bool end = b.kind == XP_UI_READER_END;
    const bool emptyBookmarks = b.kind == XP_UI_READER_BOOKMARKS && (b.flags & 1);
    auto mapped =
        keypad ? mappedInputManager.mapDirectionalLabels(tr(STR_BACK), tr(STR_SELECT), "<", ">", "^", "v")
               : mappedInputManager.mapLabels(tr(STR_BACK), emptyBookmarks ? "" : (end ? tr(STR_OPEN) : tr(STR_SELECT)),
                                              interval ? "-" : tr(STR_DIR_UP), interval ? "+" : tr(STR_DIR_DOWN));
    leaf.kind = SleepListLeaf::Kind::Footer;
    leaf.labels[0] = mapped.btn1;
    leaf.labels[1] = mapped.btn2;
    leaf.labels[2] = mapped.btn3;
    leaf.labels[3] = mapped.btn4;
    return true;
  }
  if (c.kind == XP_UI_TEXT_HANDLE) {
    leaf.labels[0] = label(b, c.resource);
    return leaf.labels[0] != nullptr;
  }
  if (c.resource == XP_UI_READER_HELP) {
    leaf.kind = SleepListLeaf::Kind::Custom;
    leaf.labels[0] = label(b, c.resource);
    leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                     const SleepListLeaf& help) {
      return frame.stamp(
          [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) {
            GUI.drawHelpText(renderer, Rect(c->rect.x, c->rect.y, c->rect.w, c->rect.h), static_cast<const char*>(p));
          },
          const_cast<char*>(help.labels[0]), c, clip);
    };
    return leaf.labels[0] != nullptr;
  }
  if (c.kind == XP_UI_BITMAP) {
    leaf.kind = SleepListLeaf::Kind::Icon;
    leaf.icon = c.resource == XP_UI_READER_DELETE_ICON ? freeink::ui::bitmapFromIcon(icon_trash_2_24)
                                                       : listIconFor(UIIcon::Bookmark, 32);
    return true;
  }
  return false;
}

// The leaf stays off the header routes, which are the deepest of a list.
[[gnu::noinline]] bool freezeLeaf(const Bindings& b, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  SleepListLeaf leaf;
  return describe(const_cast<Bindings*>(&b), c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
}

// This frame is below the option popup over a list, so it holds no copy of the command.
[[gnu::noinline]] bool freezeReaderHeader(ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                                          const char* title, uint8_t kind, const HeaderSample* frozen) {
  return frame.screenHeader(c, clip, title, nullptr, true, nullptr, frozen, themeHeader(kind));
}

// Live rows only. A detached sleep list needs the self-contained header leaf of describe.
struct LiveRows {
  const Bindings& labels;
  static bool freeze(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
};
// A reader screen also lends its frozen header status.
struct ReaderRows : LiveRows {
  const HeaderSample* frozen;
};

bool LiveRows::freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  const auto& rows = *static_cast<const LiveRows*>(p);
  const auto& b = rows.labels;
  const bool files =
      b.kind == FILES && c.resource >= XP_UI_FILE_HEADER_FOLDER && c.resource <= XP_UI_FILE_HEADER_PICKER;
  if (files && b.flags && c.resource == XP_UI_FILE_HEADER_FOLDER) return true;
  const bool library = b.kind == LIBRARY && c.resource == XP_UI_LIBRARY_HEADER;
  const bool reader = b.kind < LIBRARY && c.resource == XP_UI_READER_HEADER;
  if (!files && !library && !reader) return freezeLeaf(b, frame, c, clip);
  const auto* title = label(b, c.resource);
  if (files && !title) return false;
  if (library) return freezeLibraryHeader(frame, c, clip, title, *static_cast<XpLibraryHeader*>(b.header));
  if (files) return frame.screenHeader(c, clip, title, nullptr, true);
  return freezeReaderHeader(frame, c, clip, title, b.kind, static_cast<const ReaderRows&>(rows).frozen);
}

// Pointer results keep the calls below tail calls. The popup over a list is the
// deepest render route, so neither step may leave a frame under the other.
[[gnu::noinline]] Delivery* copy(Delivery& request, const XpUiScene& scene) {
  const bool done =
      captureSleepList(renderer, scene.commands, scene.command_count, *static_cast<const Receipt*>(request.receipt),
                       &request.labels, describe, *request.out);
  return done ? &request : nullptr;
}

// Keeps the scene from being spilled in visit, which would cost it 16 B.
[[gnu::noinline]] ListBandPresentation* allocate(const XpUiScene& scene) {
  return makeUniqueNoThrow<ListBandPresentation>(renderer, scene).release();
}

[[gnu::noinline]] Delivery* visit(Delivery& request, const XpUiScene& scene) {
  std::unique_ptr<ListBandPresentation> frame(allocate(scene));
  if (!frame) return nullptr;
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (request.labels.kind == XP_UI_READER_MENU) metrics.measureSpace(UI_10_FONT_ID, request.labels.overlay ? 3 : 1);
  if (request.labels.kind == XP_UI_READER_BOOKMARKS)
    frame->popupUnderlay = ListBandPresentation::PopupUnderlay::Bookmarks;
  frame->replay(*static_cast<const Receipt*>(request.receipt));
  ReaderRows rows{{request.labels}, nullptr};
  const XpUiPaint paint{&rows, nullptr, nullptr, [](void*, uint32_t, uint32_t g) -> uint8_t { return g == 1; },
                        nullptr};
  const bool done = frame->prepare(paint, LiveRows::freeze, true) && frame->reproducesOriginal() &&
                    ListBandPresentation::deliver(std::move(frame), request.visit, request.context, request.out);
  return done ? &request : nullptr;
}

// The caller retries a refused repeatable copy with one frozen plan.
Delivery* deliver(Delivery& request, const XpUiScene& scene) {
  return request.labels.repeat ? copy(request, scene) : visit(request, scene);
}

extern "C" void xp_app_reader_list_navigation_drop(void*);
extern "C" bool xp_app_reader_list_navigation_rows(const void*, void*);

class ReaderListNavigation final : public NavigationList {
 public:
  ReaderListNavigation(const ReaderRecord& record, void* navigation)
      : NavigationList(KIND, ::renderer, record.receipt), navigation(navigation), kind(record.kind) {}
  ~ReaderListNavigation() { xp_app_reader_list_navigation_drop(navigation); }

 private:
  void* navigation;
  uint8_t kind;
  static bool rebuild(NavigationList& kept, DetachedRows& rows) {
    auto& self = static_cast<ReaderListNavigation&>(kept);
    Delivery request{};
    request.receipt = &self.receipt;
    request.out = &rows;
    request.labels.kind = self.kind;
    return xp_app_reader_list_navigation_rows(self.navigation, &request);
  }
  static constexpr Kind KIND = kindOf<ReaderListNavigation>(rebuild);
};
}  // namespace

extern "C" bool xp_native_reader_list_handoff(const void* slot, void* navigation) {
  const auto* source = renderer.presentationSource();
  if (!source || source != slot || source->owner != slot) return false;
  auto* next = new (std::nothrow) ReaderListNavigation(*static_cast<const ReaderRecord*>(slot), navigation);
  if (!next) return false;
  NavigationList::handoff(renderer, next);
  return true;
}

static Bindings borrow(const XpUiPaint& paint, const XpReaderListResources& args) {
  auto* header = args.kind == LIBRARY ? static_cast<XpLibraryBinding*>(paint.context)->header : nullptr;
  return {args.text, paint.context, header, args.kind, args.flags, args.overlay_count != 0, false};
}

bool deliverReaderList(const XpUiScene& scene, const XpUiPaint& paint, const XpReaderListResources& args) {
  auto& request = *static_cast<Delivery*>(args.delivery);
  // The retained kind and the caller's copy mode stay with the request.
  const uint8_t kind = request.labels.kind;
  const bool repeat = request.labels.repeat;
  request.labels = borrow(paint, args);
  request.labels.kind = kind;
  request.labels.repeat = repeat;
  return deliver(request, scene);
}

void* replayReaderList(const XpUiScene& scene, void* request) {
  return deliver(*static_cast<Delivery*>(request), scene);
}

static void recordReaderList(ListBandPresentation& frame, const XpUiScene& scene, const XpReaderListResources& args) {
  // Rust adds its operands after a complete preparation and before publication.
  auto* receipt = ::new (args.storage) Receipt{};
  receipt->source = {receipt, args.replay};
  receipt->commands = scene.command_count;
  if (args.frozen) receipt->status = *args.frozen;
  frame.record(*receipt);
}

// Files and Library read the cuts saved in their own commands. The working copy
// stays off the reader screens' frame.
[[gnu::noinline]] static bool prepareShelf(ListBandPresentation& frame, const XpUiScene& scene, const XpUiPaint& paint,
                                           const XpReaderListResources& args) {
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  recordReaderList(frame, scene, args);
  const Bindings labels = borrow(paint, args);
  LiveRows rows{labels};
  RowCuts cuts;
  cuts.read(scene.commands, scene.command_count);
  auto& receipt = *static_cast<Receipt*>(args.storage);
  frame.record(receipt, &cuts);
  const bool ready = frame.collect(paint, true) && frame.freezeResources(LiveRows::freeze, &rows) && frame.install() &&
                     frame.listWindow(ListBandPresentation::WindowScreen::List);
  frame.record(receipt);
  return ready;
}

bool prepareReaderList(ListBandPresentation& frame, const XpUiScene& scene, const XpUiPaint& paint,
                       const XpReaderListResources& args) {
  if (args.kind == FILES || args.kind == LIBRARY) return prepareShelf(frame, scene, paint, args);
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (args.kind == XP_UI_READER_MENU) metrics.measureSpace(UI_10_FONT_ID, args.overlay_count ? 3 : 1);
  recordReaderList(frame, scene, args);
  if (metrics.active() && args.kind == XP_UI_READER_CHAPTERS) frame.chapterCuts = args.cuts;
  const Bindings labels = borrow(paint, args);
  ReaderRows rows{{labels}, args.frozen};
  if (!frame.collect(paint, true) || !frame.freezeResources(LiveRows::freeze, &rows) || !frame.install() ||
      (args.kind != XP_UI_READER_END && !frame.listWindow(ListBandPresentation::WindowScreen::ReaderMenu)))
    return false;
  if (args.observed) *args.observed = static_cast<const Receipt*>(args.storage)->status;
  return true;
}
#endif
