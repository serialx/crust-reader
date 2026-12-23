#pragma once
#include <functional>
#include <string>
#include <vector>

class GfxRenderer {
 public:
  std::vector<std::string> messages;
  std::function<void()> onPopup;
};
struct FixtureGUI {
  void drawPopup(GfxRenderer& renderer, const char* text) {
    renderer.messages.emplace_back(text);
    if (renderer.onPopup) renderer.onPopup();
  }
};
inline FixtureGUI GUI;
inline GfxRenderer renderer;
