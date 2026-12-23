#include "ReaderListPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <I18n.h>
#include <Memory.h>
#include <xp_library_physical.h>
#include <xp_ui_home.h>
#include <xp_ui_reader_chrome.h>
#include <xp_ui_utility.h>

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
// Reader screens keep these operands in Rust (epub/children/menu_underlay.rs). Only
// the receipt and the kind before them are shared. Files and Library still keep
// their live operands here.
struct ReaderRecord {
  Receipt receipt;
  uint8_t kind, flags;
  uint16_t reserved;
  const XpUiCommand* commands;
  const void* owner;
  const void* context;
  decltype(XpReaderLabels::text) text;
};
static_assert(offsetof(ReaderRecord, receipt) == 0 && offsetof(ReaderRecord, kind) == XP_READER_LIST_KIND);
static_assert(sizeof(ReaderRecord) <= sizeof(XpUiReaderTheme));
static_assert(sizeof(Receipt) <= sizeof(XpUiUtilityLayout));
static_assert(sizeof(Delivery) == 32);
using Bindings = XpReaderListLabels;
const char* label(const Bindings& b, uint32_t handle) { return b.text(b.owner, handle); }
XpUiCommand headerCommand(const XpUiCommand& source, uint8_t kind) {
  auto command = source;
  if (kind == XP_UI_READER_MENU || kind == XP_UI_READER_CHAPTERS) {
    const auto r = UITheme::getInstance().getHeaderRect(renderer, true, false);
    command.rect = {static_cast<int16_t>(r.x), static_cast<int16_t>(r.y), static_cast<int16_t>(r.width),
                    static_cast<int16_t>(r.height)};
  }
  return command;
}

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
      return frame.screenHeader(headerCommand(c, header.iconId), clip, header.labels[0], nullptr, true);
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
  const XpUiPaint paint{&request.labels, nullptr, nullptr,
                        [](void*, uint32_t, uint32_t g) -> uint8_t { return g == 1; }, nullptr};
  const auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    const auto& b = *static_cast<const Bindings*>(p);
    // Live replay must record the same operations as the painted header.
    // Only a detached sleep list needs the self-contained header leaf.
    if (b.kind == LIBRARY && c.resource == XP_UI_LIBRARY_HEADER)
      return freezeLibraryHeader(frame, c, clip, label(b, c.resource), *static_cast<XpLibraryHeader*>(b.header));
    if (b.kind == FILES && b.flags && c.resource == XP_UI_FILE_HEADER_FOLDER) return true;
    SleepListLeaf leaf;
    return describe(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
  };
  const bool done = frame->prepare(paint, freeze, true) && frame->reproducesOriginal() &&
                    ListBandPresentation::deliver(std::move(frame), request.visit, request.context, request.out);
  return done ? &request : nullptr;
}

// The caller retries a refused repeatable copy with one frozen plan.
Delivery* deliver(Delivery& request, const XpUiScene& scene) {
  return request.labels.repeat ? copy(request, scene) : visit(request, scene);
}

// Files and Library only. Reader screens store xp_reader_list_replay.
bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
  auto& record = *static_cast<ReaderRecord*>(p);
  const XpUiScene scene{record.commands, nullptr, nullptr, 1, record.receipt.commands, 0, 0, XP_UI_NONE, 0};
  Delivery request{&record.receipt,
                   use,
                   context,
                   detached,
                   {[](void* p, uint32_t handle) {
                      const auto& r = *static_cast<const ReaderRecord*>(p);
                      return r.text(r.owner, r.context, handle, r.flags);
                    },
                    &record, const_cast<void*>(record.context), record.kind, record.flags, false, detached && repeat}};
  if (request.labels.repeat && copy(request, scene)) return true;
  request.labels.repeat = false;
  return visit(request, scene);
}
extern "C" void xp_app_reader_list_navigation_drop(void*);
extern "C" bool xp_app_reader_list_navigation_rows(const void*, void*);

class ReaderListNavigation final : public NavigationList {
 public:
  ReaderListNavigation(const ReaderRecord& record, void* navigation)
      : NavigationList(::renderer, record.receipt), navigation(navigation), kind(record.kind) {}
  ~ReaderListNavigation() override { xp_app_reader_list_navigation_drop(navigation); }

 private:
  void* navigation;
  uint8_t kind;
  bool rebuild(DetachedRows& rows) override {
    Delivery request{};
    request.receipt = &receipt;
    request.out = &rows;
    request.labels.kind = kind;
    return xp_app_reader_list_navigation_rows(navigation, &request);
  }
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
  if (!args.replay) {
    auto* record = static_cast<ReaderRecord*>(args.storage);
    receipt->source.replay = replay;
    record->kind = args.kind;
    record->flags = args.flags;
    record->commands = scene.commands;
    record->owner = args.labels.owner;
    record->context = args.labels.context;
    record->text = args.labels.text;
  }
  frame.record(*receipt);
}

bool prepareReaderList(ListBandPresentation& frame, const XpUiScene& scene, const XpUiPaint& paint,
                       const XpReaderListResources& args) {
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (args.kind == XP_UI_READER_MENU) metrics.measureSpace(UI_10_FONT_ID, args.overlay_count ? 3 : 1);
  recordReaderList(frame, scene, args);
  if (metrics.active() && args.kind == XP_UI_READER_CHAPTERS) frame.chapterCuts = args.cuts;
  struct Current {
    const XpReaderListResources& args;
    const XpUiPaint& paint;
  } current{args, paint};
  auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    const auto& [args, source] = *static_cast<Current*>(p);
    if (c.resource == XP_UI_READER_HEADER) {
      return frame.screenHeader(headerCommand(c, args.kind), clip, args.text(source.context, c.resource), nullptr, true,
                                nullptr, args.frozen);
    }
    if (args.kind == LIBRARY && c.resource == XP_UI_LIBRARY_HEADER)
      return freezeLibraryHeader(frame, c, clip, args.text(source.context, c.resource),
                                 *static_cast<XpLibraryBinding*>(source.context)->header);
    if (args.kind == FILES && args.flags && c.resource == XP_UI_FILE_HEADER_FOLDER) return true;
    Bindings bindings = borrow(source, args);
    SleepListLeaf leaf;
    return describe(&bindings, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
  };
  if (args.kind == FILES || args.kind == LIBRARY) {
    RowCuts cuts;
    cuts.read(scene.commands, scene.command_count);
    auto& record = *static_cast<ReaderRecord*>(args.storage);
    // Library lends its mutable header scratch for exactly the row loan.
    if (args.kind == LIBRARY) record.context = static_cast<XpLibraryBinding*>(paint.context)->header;
    frame.record(record.receipt, &cuts);
    const bool ready = frame.collect(paint, true) && frame.freezeResources(freeze, &current) && frame.install() &&
                       frame.listWindow(ListBandPresentation::WindowScreen::List);

    frame.record(record.receipt);
    return ready;
  }
  if (!frame.collect(paint, true) || !frame.freezeResources(freeze, &current) || !frame.install() ||
      (args.kind != XP_UI_READER_END && !frame.listWindow(ListBandPresentation::WindowScreen::ReaderMenu)))
    return false;
  if (args.observed) *args.observed = static_cast<const Receipt*>(args.storage)->status;
  return true;
}
#endif
