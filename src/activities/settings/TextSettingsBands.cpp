#include "TextSettingsBands.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Epub/hyphenation/Hyphenator.h>
#include <I18n.h>
#include <Logging.h>
#include <Memory.h>

#include "CrossPointSettings.h"
#include "components/UITheme.h"
#include "fontIds.h"
const XpParaAllocator* paragraphPhysicalAllocator();

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace textsettings {
namespace {
struct Capture {
  Bands& bands;
  void* owner;
  const XpUiTextPreviewOps& ops;
  std::unique_ptr<Preview> preview;

  static bool freeze(void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& capture = *static_cast<Capture*>(raw);
    auto& b = capture.bands;
    switch (c.resource) {
      case XP_UI_READER_HEADER: {
        const auto r = UITheme::getInstance().getHeaderRect(b.renderer, true, false);
        auto header = c;
        header.rect = {static_cast<int16_t>(r.x), static_cast<int16_t>(r.y), static_cast<int16_t>(r.width),
                       static_cast<int16_t>(r.height)};
        return frame.screenHeader(header, clip, tr(STR_TEXT_SETTINGS), nullptr, true);
      }
      case XP_UI_READER_FOOTER:
        return frame.footer(
            c, clip,
            b.input.mapLabels(tr(STR_BACK), b.label(capture.owner, c.resource), tr(STR_DIR_UP), tr(STR_DIR_DOWN)));
      case XP_UI_TEXT_PREVIEW: {
        if (!capture.preview) {
          LOG_ERR("TXT", "Cannot allocate preview (%zu bytes)", sizeof(Preview));
          return false;
        }
        const auto& preview = *capture.preview;
        struct Stamp {
          Capture& capture;
          const XpUiCommand& command;
          XpUiRect clip;
        } stamp{capture, c, clip};
        auto caption = [](void* p) {
          auto& s = *static_cast<Stamp*>(p);
          return s.capture.bands.frame->stamp(
              [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
                auto& capture = *static_cast<Capture*>(p);
                capture.preview->drawCaption(capture.bands.renderer, capture.bands.caption);
              },
              &s.capture, s.command, s.clip);
        };
        return capture.ops.record(&preview.key, &preview.geometry, b.layout.arena.get(), b.layout.size,
                                  frame.recordingList(), clip, static_cast<uint8_t>(b.renderer.getOrientation()),
                                  &stamp, caption);
      }
      default:
        return frame.text(c, clip, b.label(capture.owner, c.resource));
    }
  }
};
}  // namespace

[[gnu::noinline]] bool Bands::prepare(const XpUiScene& scene, const XpUiPaint& paint, const XpUiTextPreviewOps& ops) {
  frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) {
    LOG_ERR("TXT", "Cannot allocate band frame (%zu bytes)", sizeof(ListBandPresentation));
    return false;
  }
  UiPlanMetrics metrics(delivery ? renderer.getFontMap().raw() : nullptr);
  if (delivery)
    frame->replay(receipt);
  else
    frame->record(receipt);
  if (!frame->collect(paint, true)) return false;
  {
    Capture capture{*this, paint.context, ops, nullptr};
    if (const auto* command = frame->collectedResource(XP_UI_TEXT_PREVIEW)) {
      capture.preview = makeUniqueNoThrow<Preview>(fontId);
      if (!capture.preview) {
        LOG_ERR("TXT", "Cannot allocate preview (%zu bytes)", sizeof(Preview));
        return false;
      }
      auto& preview = *capture.preview;
      XpUiTextSample sample{&preview.key,
                            &preview.geometry,
                            &layout.key,
                            layout.arena.release(),
                            &layout.size,
                            renderer.getFontMap().raw(),
                            paragraphPhysicalAllocator(),
                            Hyphenator::preferredLanguageId(),
                            UI_10_FONT_ID,
                            padding,
                            gap,
                            SETTINGS.lineSpacing,
                            SETTINGS.sdFontFamilyName[0] != 0,
                            renderer.getFontCacheManager() != nullptr};
      layout.arena.reset(ops.layout(&sample, command->rect));
      if (preview.geometry.text_visible && !layout.arena) {
        LOG_ERR("TXT", "Cannot build text preview page");
        return false;
      }
    }
    if (!frame->freezeResources(Capture::freeze, &capture)) return false;
  }
  if (!delivery) return frame->install();
  return frame->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(frame), delivery->visit, delivery->context, delivery->rows);
}

bool present(const Frame& f, const XpUiScene& scene, const XpUiPaint& paint) {
  using Receipt = ListBandPresentation::Receipt;
  static_assert(sizeof(Receipt) == 52 && alignof(Receipt) == 4);
  auto* slot = static_cast<Receipt*>(f.source.owner);
  Receipt committed{f.source, {}, 0, scene.command_count};
  if (f.delivery && slot->commands != scene.command_count) return false;
  Bands bands{renderer,
              mappedInputManager,
              f.delivery ? *slot : committed,
              previewLayout(f.storage),
              f.caption,
              f.label,
              f.font,
              f.padding,
              f.gap,
              f.delivery};
  if (!bands.prepare(scene, paint, f.ops)) return false;
  if (f.delivery) return true;
  // Publish consumes the scratch hits and writes the Rust operands after the receipt.
  f.publish(paint.context, f.font, scene.command_count);
  auto* saved = ::new (slot) Receipt(committed);
  renderer.publishPresentation(&saved->source);
  LOG_INF("FBF", "TextSettings bands=%u", bands.frame->bands());
  return true;
}
}  // namespace textsettings
#endif
