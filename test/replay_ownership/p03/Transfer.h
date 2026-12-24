#pragma once

#include <xp_ui_network.h>

static constexpr int UI_10_FONT_ID = 10, UI_12_FONT_ID = 12;
static constexpr auto STR_FILE_TRANSFER = "Transfer", STR_BACK = "Back", STR_SELECT = "Select";
static const char* tr(const char* text) { return text; }

namespace QrUtils {
bool freeze(ListBandPresentation& frame, GfxRenderer& gfx, const char* text, const XpUiCommand& c, XpUiRect clip) {
  return freeze(frame, gfx, reinterpret_cast<const uint8_t*>(text), strlen(text), c, clip);
}
}  // namespace QrUtils
#include "transfer.inc"
extern "C" SimpleBinding bind_transfer(uint64_t*, const Labels*, const XpUiCommand*, size_t);

// Model the active sleep subscriber's transient toast. The native sleep
// bridge must reach the root through it, even on a non-repeat capture.
struct SubscriberToast final : OwnedPresentation {
  explicit SubscriberToast(const PresentationSource* source) : OwnedPresentation(LAYER, source) {}
  static bool rows(OwnedPresentation* self, Use, void*, DetachedRows* out, bool repeat) {
    assert(out && out->forSleep);
    return self->root()->captureDetachedRows(*out, repeat);
  }
  static constexpr Operations LAYER{rows, destroy<SubscriberToast>};
};

static void checkTransfer() {
  for (bool calibre : {false, true}) {
    DetachedRows sleeping;
    {
      uint64_t slot[32]{};
      char title[] = "Published", payload[] = "X", name[] = "Receipt";
      Labels original{};
      original.calibre = calibre;
      original.title = title;
      original.text[3] = payload;
      original.text[7] = payload;
      original.text[10] = name;
      XpUiCommand commands[4]{};
      commands[0].kind = XP_UI_CLEAR;
      for (int i = 1; i < 4; ++i) {
        commands[i].kind = XP_UI_BITMAP;
        commands[i].generation = 1;
      }
      commands[1].resource = XP_UI_NETWORK_HEADER;
      commands[2].resource = calibre ? uint32_t{XP_UI_CALIBRE_RECEIVING_TEXT} : XP_UI_WEB_WIFI_QR;
      commands[3].resource = calibre ? uint32_t{XP_UI_NETWORK_FOOTER} : XP_UI_WEB_URL_QR;
      XpUiScene scene{commands, nullptr, nullptr, 1, 4};
      ListBandPresentation frame(renderer, scene);
      auto binding = bind_transfer(slot, &original, commands, 4);
      const char* label = nullptr;
      assert(recordTransfer(frame, scene, slot, binding.replay, label));
      assert(!strcmp(label, calibre ? "CalibreConnect" : "Web server"));
      original = {};
      auto& source = frame.history->source;
      int visits = 0;
      auto visit = [](void* p, PresentationRows&) { ++*static_cast<int*>(p); };
      assert(!source.withPresentationRows(visit, &visits));
      renderer.current = &source;
      assert(!source.replay(slot, nullptr, nullptr, nullptr, false));
      assert(!source.replay(slot, visit, &visits, &output, false));
      auto* receipt = reinterpret_cast<ListBandPresentation::Receipt*>(slot);
      receipt->commands = 3;
      assert(!source.captureDetachedRows(output, true));
      receipt->commands = 4;
      commands[2].generation = 2;
      assert(!source.withPresentationRows(visit, &visits));
      commands[2].generation = 1;
      scenario = "digest";
      assert(!source.withPresentationRows(visit, &visits) && !visits);
      if (!calibre) {
        scenario = "encode";
        assert(!source.captureDetachedRows(output, true) && !output);
      }
      scenario.clear();
      assert(source.withPresentationRows(visit, &visits) && visits == 1);
      assert(source.captureDetachedRows(output) && !output.canReleasePixels());
      output.reset();
      // Deny each allocation, including both module buffers and their copies.
      for (bool repeat : {false, true}) {
        attempts = 0;
        assert(source.captureDetachedRows(output, repeat));
        const int allocations = attempts;
        output.reset();
        for (deny = 1; deny <= allocations; ++deny) {
          attempts = 0;
          assert(!source.captureDetachedRows(output, repeat) && !output && attempts == deny);
        }
        deny = 0;
      }
      // A subscriber visits the still-live picture before exit. Sleep owns
      // independent operands and asks for its first pixels after teardown.
      receipt->popups[0] = {{ROM}, -1, ListBandPresentation::Popup::Kind::Message};
      assert(source.withPresentationRows(visit, &visits) && visits == 2);
      builds = 0;
      assert(source.captureDetachedRows(output, true) && output.canReleasePixels());
      SubscriberToast toast(&source);
      renderer.current = &toast;
      void* owner = nullptr;
      const DetachedRows::Operations* operations = nullptr;
      assert(xp_native_sleep_capture(false, false, &owner, &operations));
      sleeping.adopt(owner, *operations);
      assert(sleeping.canReleasePixels() && !builds);
      xp_transfer_forget(slot);
      assert(!renderer.current && !source.withPresentationRows(visit, &visits));
      title[0] = payload[0] = name[0] = '?';
      commands[2].resource = 0;
    }
    scenario = "digest";
    assert(!output.prepare() && !output);
    scenario.clear();
    for (int i = 0; i < 2; ++i) {
      seen.clear();
      assert(sleeping.prepare() && *sleeping.band(7, 1) == 73);
      assert(std::count(seen.begin(), seen.end(), "Published") == 1);
      assert(std::count(seen.begin(), seen.end(), "ROM") == 1);
      assert(std::count(seen.begin(), seen.end(), calibre ? "Receipt" : "qr") == (calibre ? 1 : 2));
      assert(sleeping.releasePixels());
    }
    sleeping.reset();
  }
}
