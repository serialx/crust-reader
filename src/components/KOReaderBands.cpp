#include "KOReaderBands.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FreeInkUIIcon.h>
#include <I18n.h>
#include <Memory.h>

#include "SleepListSource.h"
#include "UITheme.h"
#include "icons/opdsIcons.h"
#include "icons/search32.h"
#include "util/QrUtils.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct Bindings {
  const XpUiPaint& paint;
  const XpKoLabels& labels;
  const HeaderSample* header = nullptr;
};

// CatalogUiActivity::renderCatalogPopup: the title keeps the presented header sample.
void frozenTitle(SleepListLeaf& leaf, const HeaderSample* header, bool search) {
  leaf.kind = SleepListLeaf::Kind::Custom;
  leaf.back = search;
  leaf.labels[2] = reinterpret_cast<const char*>(header);
  leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                   const SleepListLeaf& l) {
    return frame.screenHeader(c, clip, l.labels[0], nullptr, true, l.back ? &icon_search_32 : nullptr,
                              reinterpret_cast<const HeaderSample*>(l.labels[2]));
  };
}

bool describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  const auto& b = *static_cast<Bindings*>(raw);
  const auto* view = static_cast<const XpKoView*>(b.paint.context);
  const uint8_t* mask = nullptr;
  switch (b.labels.resolve(view, &c, leaf.labels, &mask)) {
    case XP_KO_TITLE:
      if (b.header) {
        frozenTitle(leaf, b.header, false);
        break;
      }
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.back = true;
      break;
    case XP_KO_HINTS: {
      const auto hints = mappedInputManager.mapLabels(leaf.labels[0], leaf.labels[1], leaf.labels[2], leaf.labels[3]);
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      if (c.font == 4) {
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
      break;
    }
    case XP_KO_ICON:
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = {mask, 24, 24, freeink::ui::BitmapFormat::Mask1};
      return mask != nullptr;
    case XP_KO_LABEL:
      break;
    case XP_KO_SEARCH_TITLE:
      if (b.header) {
        frozenTitle(leaf, b.header, true);
        break;
      }
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& l) {
        return frame.screenHeader(c, clip, l.labels[0], nullptr, true, &icon_search_32);
      };
      break;
    case XP_KO_PAGE_ICON: {
      static constexpr const freeink::Icon* icons[] = {&icon_page_first_32, &icon_page_prev_32, &icon_page_next_32,
                                                       &icon_page_last_32};
      const uint32_t index = c.resource - 0x80000010u;
      if (index >= 4) return false;
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = freeink::ui::bitmapFromIcon(*icons[index]);
      return true;
    }
    case XP_KO_QR:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& l) {
        return QrUtils::freeze(frame, renderer, reinterpret_cast<const uint8_t*>(l.labels[0]), strlen(l.labels[0]), c,
                               clip);
      };
      break;
    case XP_KO_CENTERED:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& leaf) {
        auto placed = c;
        placed.rect.x +=
            (c.rect.w - renderer.getTextWidth(c.font, leaf.labels[0], static_cast<EpdFontFamily::Style>(c.style))) / 2;
        return frame.text(placed, clip, leaf.labels[0]);
      };
      break;
  }
  return leaf.labels[0] != nullptr;
}

bool freeze(void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  SleepListLeaf leaf;
  return describe(raw, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
}
}  // namespace

bool KOReaderBands::deliver(const XpUiScene& scene, const XpUiPaint& paint, const XpKoLabels& labels) const {
  Bindings bindings{paint, labels};
  if (repeat && rows)
    return captureSleepList(renderer, scene.commands, capacity, *original, &bindings, describe, *rows);
  auto copy = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!copy) return false;
  copy->replay(*original);
  if (settings) copy->popupUnderlay = ListBandPresentation::PopupUnderlay::Settings;
  return copy->collect(paint, true) && copy->freezeResources(freeze, &bindings) && copy->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(copy), use, context, rows);
}

bool KOReaderBands::prepare(ListBandPresentation& frame, const XpUiScene& scene, const XpUiPaint& paint,
                            const XpKoLabels& labels) const {
  using Receipt = ListBandPresentation::Receipt;
  // Copy the sample first: the new receipt may reuse the presented slot.
  HeaderSample header{};
  if (labels.header) header = static_cast<const Receipt*>(labels.header)->status;
  Bindings bindings{paint, labels, labels.header ? &header : nullptr};
  // The OPDS list provides this much aligned space when the arena is full.
  static_assert(sizeof(Receipt) <= 16 * sizeof(uintptr_t) && alignof(Receipt) <= alignof(uintptr_t));
  // Preserve the section adapter's receipt threshold (three extra pointers).
  if (settings) frame.popupUnderlay = ListBandPresentation::PopupUnderlay::Settings;
  const size_t slots =
      (sizeof(Receipt) + (settings ? 3 * sizeof(void*) : 0) + sizeof(XpUiCommand) - 1) / sizeof(XpUiCommand);
  void* slot = nullptr;
  if (scene.command_count + slots <= capacity)
    slot = const_cast<XpUiCommand*>(scene.commands) + capacity - slots;
  else if (!scene.interaction_count)
    slot = unusedHits;
  if (slot) frame.record(*::new (slot) Receipt{source, header, 0, scene.command_count});
  return frame.collect(paint, slot != nullptr) && frame.freezeResources(freeze, &bindings) && frame.install() &&
         (!settings || !slot || frame.listWindow(ListBandPresentation::WindowScreen::PopupUnderlay));
}
#endif
