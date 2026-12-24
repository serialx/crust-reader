#pragma once

#include <xp_ui_network.h>

static constexpr int UI_10_FONT_ID = 10, UI_12_FONT_ID = 12;
static const char* STR_SETTINGS_TITLE = "Settings";
static constexpr auto STR_FILE_TRANSFER = "Transfer";
static constexpr auto CROSSPOINT_VERSION = ROM;
static constexpr auto STR_BACK = "Back", STR_SELECT = "Select", STR_DIR_UP = "Up", STR_DIR_DOWN = "Down";
static const char* tr(const char* text) { return text; }
static struct {
  const uint8_t* settings32[6];
} XP_READER_ICONS;

struct NetworkModeSelectionActivity {
  bool describeSleepRow(const XpUiCommand& c, SleepListLeaf& leaf) {
    if (c.resource != 2) return false;
    leaf.labels[0] = "Join";
    return true;
  }
};

#include "menu.inc"
extern "C" bool bind_menu(XpUiCommand*, size_t, XpUiCommand*, size_t, void*, const char* const*, SimpleBinding*);
extern "C" bool freeze_network(void*, void*, const XpUiCommand*, size_t, DetachedRows*);

static void checkMenu() {
  // A 72-byte native prefix plus ten host words. The RV32 assertions cover the three-slot target.
  constexpr size_t slots = 5;
  NetworkModeSelectionActivity selector;
  for (auto* network : {static_cast<NetworkModeSelectionActivity*>(nullptr), &selector}) {
    for (size_t spare = 0; spare <= slots + 2; ++spare) {
      alignas(void*) XpUiCommand commands[4 + slots + 2]{};
      auto* tail = commands + 4;
      char label[] = "Original";
      const char* labels[6] = {"A", "B", "C", "D", "E", label};
      SimpleBinding binding{};
      assert(!bind_menu(commands, 4, tail + 1, spare, network, labels, &binding));
      assert(bind_menu(commands, 4, tail, spare, network, labels, &binding) == (spare >= slots));
      if (spare < slots) continue;
      commands[0].kind = XP_UI_CLEAR;
      for (int i = 1; i < 4; ++i) {
        commands[i].kind = XP_UI_BITMAP;
        commands[i].generation = 1;
      }
      commands[1].resource = network ? XP_UI_NETWORK_HEADER : 0x80000001u;
      commands[2].resource = network ? 2 : 21;
      commands[3].resource = network ? XP_UI_NETWORK_FOOTER : 0x80000002u;
      XpUiScene scene{commands, nullptr, nullptr, 1, 4};
      ListBandPresentation frame(renderer, scene);
      auto record = [&] { recordMenu(frame, scene, binding.slot, binding.replay); };
      record();
      assert(frame.history == binding.slot);
      if (!network && spare > slots) {
        auto* cut = tail + spare - 1;
        assert(frame.homeTitle == cut);
        cut->resource = reinterpret_cast<uintptr_t>(STR_SETTINGS_TITLE);
        cut->text_len = 3;
        record();
        assert(cut->text_len == 3);
        STR_SETTINGS_TITLE = "Edited";
        record();
        assert(!cut->text_len && !cut->resource);
        STR_SETTINGS_TITLE = "Settings";
        scenario = "builtin";
        frame.homeTitle = nullptr;
        record();
        assert(!frame.homeTitle);
        scenario.clear();
      } else {
        assert(!frame.homeTitle);
      }
      auto& source = frame.history->source;
      renderer.current = &source;
      xp_native_menu_forget(commands, 4);
      assert(renderer.current == &source);
      if (network) {
        // A kept menu lends a copy of the receipt with a new selector and rebuilt commands.
        auto copy = *frame.history;
        copy.source = {&copy, nullptr};
        XpUiCommand rebuilt[4];
        std::copy_n(commands, 4, rebuilt);
        renderer.current = nullptr;
        seen.clear();
        assert(freeze_network(&copy, network, rebuilt, 4, &output) && output);
        for (auto* text : {"Transfer", "Join", "S"}) assert(std::count(seen.begin(), seen.end(), text) == 1);
        output.reset();
        assert(!freeze_network(&copy, network, rebuilt, 3, &output) && !output);
        for (auto fault : {"digest", "frame"}) {
          scenario = fault;
          attempts = 0;
          deny = scenario == "frame";
          assert(!freeze_network(&copy, network, rebuilt, 4, &output) && !output);
          scenario.clear();
          deny = 0;
        }
        renderer.current = &source;
      }
      labels[5] = "Edited";
      int calls = 0;
      auto replace = [](void* ctx, PresentationRows&) {
        ++*static_cast<int*>(ctx);
        renderer.current = nullptr;
      };
      assert(!source.replay(binding.slot, nullptr, nullptr, nullptr, false));
      assert(!source.replay(binding.slot, replace, &calls, &output, false));
      commands[2].generation = 2;
      assert(!source.captureDetachedRows(output));
      commands[2].generation = 1;
      scenario = "digest";
      assert(!source.withPresentationRows(replace, &calls) && calls == 0);
      scenario.clear();
      attempts = 0;
      deny = 1;
      assert(!source.captureDetachedRows(output) && !output);
      attempts = 0;
      assert(source.captureDetachedRows(output, true) && !output.canReleasePixels());
      output.reset();
      deny = 0;
      seen.clear();
      assert(source.withPresentationRows(replace, &calls) && calls == 1 && !renderer.current);
      auto checkLabels = [&] {
        for (auto* text : {network ? "Transfer" : "Settings", network ? "Join" : "Original", "B", "S", "U", "D"})
          assert(std::count(seen.begin(), seen.end(), text) == 1);
      };
      checkLabels();
      assert(source.captureDetachedRows(output, true) && !output.canReleasePixels());
      output.reset();
      renderer.current = &source;
      assert(source.captureDetachedRows(output, true) && output.releasePixels());
      xp_native_menu_forget(commands, 4 + spare);
      assert(!renderer.current);
      strcpy(label, "Edited");
      memset(commands, 0, sizeof(commands));
      seen.clear();
      assert(output.prepare());
      checkLabels();
      output.reset();
    }
  }
}
