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
using Rebuild = decltype(XpReaderListResources::rebuild);
struct ReaderRecord {
  Receipt receipt;
  const XpUiCommand* commands;
  const void* owner;
  const void* context;
  union {
    decltype(XpReaderLabels::text) text;
    Rebuild rebuild;
  };
  uint16_t overlayCount;
  uint8_t kind, flags;
};
static_assert(sizeof(ReaderRecord) <= sizeof(XpUiReaderTheme));
static_assert(sizeof(ReaderRecord) <= sizeof(XpUiUtilityLayout));
struct Delivery {
  const ReaderRecord& record;
  PresentationSource::Use use;
  void* context;
  DetachedRows* detached;
  bool repeat;
};
struct Bindings {
  const ReaderRecord& record;
  const XpReaderListResources* current = nullptr;
  void* owner = nullptr;
  const char* label(uint32_t handle) const {
    return current ? current->text(owner, handle) : record.text(record.owner, record.context, handle, record.flags);
  }
};
XpUiCommand headerCommand(XpUiCommand command, uint8_t kind) {
  if (kind == XP_UI_READER_MENU || kind == XP_UI_READER_CHAPTERS) {
    const auto r = UITheme::getInstance().getHeaderRect(renderer, true, false);
    command.rect = {static_cast<int16_t>(r.x), static_cast<int16_t>(r.y), static_cast<int16_t>(r.width),
                    static_cast<int16_t>(r.height)};
  }
  return command;
}

bool describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& b = *static_cast<Bindings*>(raw);
  if (b.record.kind == LIBRARY) {
    if (c.resource == XP_UI_LIBRARY_FOOTER) {
      leaf.kind = SleepListLeaf::Kind::Footer;
      for (unsigned i = 0; i < 4; ++i) leaf.labels[i] = b.label(0x80000120u + i);
    } else if (c.kind == XP_UI_BITMAP) {
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = c.resource == XP_UI_READER_DELETE_ICON ? freeink::ui::bitmapFromIcon(icon_trash_2_24)
                                                         : listIconFor(static_cast<UIIcon>(*b.label(c.resource)), 32);
    } else {
      const auto* text = b.label(c.resource);
      if (!describeLibraryLeaf(c, text, leaf) && !text) return false;
    }
    return true;
  }
  if (b.record.kind == FILES) {
    if (c.resource >= XP_UI_FILE_HEADER_FOLDER && c.resource <= XP_UI_FILE_HEADER_PICKER) {
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.back = true;
    } else if (c.resource == XP_UI_FILE_FOOTER) {
      leaf.kind = SleepListLeaf::Kind::Footer;
      for (unsigned i = 0; i < 4; ++i) leaf.labels[i] = b.label(0x80000120u + i);
      return true;
    } else if (c.kind == XP_UI_BITMAP) {
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = c.resource == XP_UI_READER_DELETE_ICON ? freeink::ui::bitmapFromIcon(icon_trash_2_24)
                                                         : listIconFor(UITheme::getFileIcon(b.label(c.resource)));
      return true;
    }
    leaf.labels[0] = b.label(c.resource);
    return leaf.labels[0] != nullptr;
  }
  if (c.resource == XP_UI_READER_HEADER) {
    leaf.kind = SleepListLeaf::Kind::Custom;
    leaf.iconId = b.record.kind;
    leaf.labels[0] = b.label(c.resource);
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
    const bool end = b.record.kind == XP_UI_READER_END;
    const bool emptyBookmarks = b.record.kind == XP_UI_READER_BOOKMARKS && (b.record.flags & 1);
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
    leaf.labels[0] = b.label(c.resource);
    return leaf.labels[0] != nullptr;
  }
  if (c.resource == XP_UI_READER_HELP) {
    leaf.kind = SleepListLeaf::Kind::Custom;
    leaf.labels[0] = b.label(c.resource);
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

bool deliver(const Delivery& request, const XpUiScene& scene, Bindings& bindings) {
  auto& receipt = request.record.receipt;
  if (request.detached && request.repeat &&
      captureSleepList(renderer, scene.commands, scene.command_count, receipt, &bindings, describe, *request.detached))
    return true;
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (bindings.record.kind == XP_UI_READER_MENU)
    metrics.measureSpace(UI_10_FONT_ID, bindings.record.overlayCount ? 3 : 1);
  if (bindings.record.kind == XP_UI_READER_BOOKMARKS)
    frame->popupUnderlay = ListBandPresentation::PopupUnderlay::Bookmarks;
  frame->replay(receipt);
  const XpUiPaint paint{&bindings, nullptr, nullptr, [](void*, uint32_t, uint32_t g) -> uint8_t { return g == 1; },
                        nullptr};
  const auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    const auto& b = *static_cast<Bindings*>(p);
    const auto& record = b.record;
    if (record.kind == LIBRARY && c.resource == XP_UI_LIBRARY_HEADER) {
      // Live replay must record the same operations as the painted header.
      // Only a detached sleep list needs the self-contained header leaf.
      auto* header = b.current ? static_cast<XpLibraryBinding*>(b.owner)->header
                               : static_cast<XpLibraryHeader*>(const_cast<void*>(record.context));
      return freezeLibraryHeader(frame, c, clip, b.label(c.resource), *header);
    }
    if (record.kind == FILES && (b.current ? b.current->flags : record.flags) && c.resource == XP_UI_FILE_HEADER_FOLDER)
      return true;
    SleepListLeaf leaf;
    return describe(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
  };
  return frame->prepare(paint, freeze, true) && frame->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(frame), request.use, request.context, request.detached);
}

bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
  auto& record = *static_cast<ReaderRecord*>(p);
  Delivery request{record, use, context, detached, repeat};
  if (record.overlayCount) return record.rebuild(record.owner, record.context, record.overlayCount, &request);
  const XpUiScene scene{record.commands, nullptr, nullptr, 1, record.receipt.commands, 0, 0, XP_UI_NONE, 0};
  Bindings bindings{record};
  return deliver(request, scene, bindings);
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
    ReaderRecord record{};
    record.receipt = receipt;
    record.kind = kind;
    Delivery request{record, nullptr, nullptr, &rows, false};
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

bool deliverReaderList(const XpUiScene& scene, const XpUiPaint& paint, const XpReaderListResources& args) {
  const auto& request = *static_cast<const Delivery*>(args.delivery);
  Bindings bindings{request.record, &args, paint.context};
  return deliver(request, scene, bindings);
}

void recordReaderList(ListBandPresentation& frame, const XpUiScene& scene, const XpReaderListResources& args) {
  auto* record = ::new (args.storage) ReaderRecord{};
  record->receipt.source = {record, replay};
  record->receipt.commands = scene.command_count;
  if (args.frozen) record->receipt.status = *args.frozen;
  // Percent owns the menu operands. Its combined command buffer belongs only to this update.
  record->commands = args.rebuild ? nullptr : scene.commands;
  record->owner = args.labels.owner;
  record->context = args.labels.context;
  if (args.rebuild)
    record->rebuild = args.rebuild;
  else
    record->text = args.labels.text;
  record->overlayCount = args.overlay_count;
  record->flags = args.flags;
  record->kind = args.kind;
  frame.record(record->receipt);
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
    Bindings bindings{*static_cast<const ReaderRecord*>(args.storage), &args, source.context};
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
  if (args.observed) *args.observed = static_cast<const ReaderRecord*>(args.storage)->receipt.status;
  return true;
}
#endif
