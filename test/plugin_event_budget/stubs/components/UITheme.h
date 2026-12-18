#pragma once
#include <string>
#include <vector>

class GfxRenderer {
 public:
  std::vector<std::string> messages;
};
struct FixtureGUI {
  void drawPopup(GfxRenderer& renderer, const char* text) { renderer.messages.emplace_back(text); }
};
inline FixtureGUI GUI;
inline GfxRenderer renderer;
