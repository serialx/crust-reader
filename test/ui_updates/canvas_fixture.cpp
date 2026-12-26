#include <xp_ui_updates.h>

#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstring>
#include <memory>
#include <numeric>
#include <string>
#include <vector>

#define UI_10_FONT_ID 1
#define CROSSPOINT_VERSION "2.1.0"
struct OtaUpdater {
  std::string getLatestVersion() const { return "9.9.9"; }
};
using StaticSemaphore_t = int;
using SemaphoreHandle_t = int;
#define xSemaphoreCreateRecursiveMutexStatic(...) 1
#define xSemaphoreTakeRecursive(...)
#define xSemaphoreGiveRecursive(...)
#define vSemaphoreDelete(...)
struct GfxRenderer {
  int line = 21;
  int clip[4]{};
  int getLineHeight(int) { return line; }
  const int* getClipRect() { return clip; }
  void setClipRect(int, int, int, int) {}
  void fillRect(int, int, int, int, bool) {}
  int commands = 0;
  bool drawUiScene(XpUiScene scene, const XpUiPaint*) {
    commands = scene.command_count;
    return true;
  }

  int getScreenWidth() { return 480; }
  int getScreenHeight() { return 800; }
};
struct BaseTheme {
  static constexpr int PROGRESS_LABEL_GAP = 15;
  static inline std::vector<std::string> logged;
  static void logProgressBar(unsigned current, unsigned total) {
    const int percent = static_cast<int>((static_cast<uint64_t>(current) * 100) / total);
    char line[96];
    std::snprintf(line, sizeof(line), "Drawing progress bar: current=%u, total=%u, percent=%d", current, total,
                  percent);
    logged.emplace_back(line);
  }
};
extern "C" void capture(const char* data, size_t length) { BaseTheme::logged.emplace_back(data, length); }
struct UITheme {
  int verticalSpacing = 6;
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  UITheme& getMetrics() { return *this; }
};
struct MappedInputManager {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) { return {d, a, b, c}; }
};
namespace freeink::ui {
struct ListItem {
  const char *label = nullptr, *subtitle = nullptr, *value = nullptr;
  int16_t actionValue = 0;
};
}  // namespace freeink::ui
namespace fui = freeink::ui;
GfxRenderer renderer;
namespace frozen {
// FROZEN
}
// CURRENT
extern "C" {
void prepare(UpdateCanvas*, const XpUiUpdateState*, const char**, int, int);
bool check_rows(UpdateCanvas*, const int*, size_t, size_t);
void labels_for(UpdateCanvas*, uint8_t, int, const char**);
const char* text(UpdateCanvas*, uint32_t);
uint8_t buffered(UpdateCanvas*, const XpUiUpdateState*, XpUiScene*, XpUiUpdateFeedback*, XpUiRect*);
XpUiRect region(uint8_t, const XpUiScene*, bool);
void finish(UpdateCanvas*);
}
bool same(const char* a, const char* b) { return a && b ? !strcmp(a, b) : a == b; }

template <class C>
void setup(C& c, int seed, int group) {
  // The public update fixture, extended with mixed installed and newer rows.
  constexpr char strings[] = "\0Fixture family\0A synthetic font family description\0Latin\0";
  c.stringArena_ = std::make_unique<char[]>(sizeof(strings));
  memcpy(c.stringArena_.get(), strings, sizeof(strings));
  c.scriptGroupLabels_ = {52};
  c.families_ = {{1, 16, 0, 2, 2048, 1, false, false}, {1, 16, 0, 2, 2048, 1, true, false}};
  for (int i = 0; i < seed; ++i)
    c.families_.push_back({1, 0, 0, 1, unsigned(i * 70001), unsigned(i & 1), i % 3 != 0, i % 4 == 1});
  c.buildFilteredIndices(group);
  c.clearedCount = 5;
  c.failedCount = 2;
  c.latest = "9.9.9";
  c.errorMessage_ = "Fixture transfer error";
}

int main(int argc, char** argv) {
  MappedInputManager input;
  std::string labels[45];
  for (int i = 0; i < 45; ++i) labels[i] = std::to_string(i);
  for (int seed : {0, 3, 31})
    for (int group : {0, 1, 2})
      for (int kind = 0; kind < 4; ++kind)
        for (int phase = 0; phase < 8; ++phase) {
          frozen::UpdateCanvas old("old", renderer, input);
          UpdateCanvas now("now", renderer, input);
          for (int i = 0; i < 45; ++i) old.labels[i] = labels[i].c_str();
          setup(old, seed, group);

          auto& s = old.painting;
          s.kind = kind;
          s.phase = phase;
          s.groups.selected = group;
          s.recovery = group == 1;
          s.processed = 41;
          s.total = 99;
          s.file_count = 2;
          if (kind == 2) old.prepareRows();
          old.prepareText();
          snprintf(old.percentText, sizeof(old.percentText), "41%%");
          prepare(&now, &s, old.labels, seed, group);
          if (!check_rows(&now, old.filteredIndices_.data(), old.filteredIndices_.size(), old.paintedRowCount()))
            return 1;
          XpUiRect measured{};
          for (int i = 0; i <= old.paintedRowCount(); ++i) {
            now.next.list.selected = old.next.list.selected = i;
            for (int hint = 0; hint <= 6; ++hint) {
              const auto h = old.hintLabels(hint);
              const char* expected[] = {old.screenTitle(), old.headerSubtitle(), h.btn1, h.btn2, h.btn3, h.btn4};
              const char* result[6];
              labels_for(&now, hint, i, result);
              if (argc > 1 && argv[1][0] == 'l') result[0] = "wrong";
              for (int j = 0; j < 6; ++j)
                if (!same(expected[j], result[j])) return 1;
            }
          }
          for (uint32_t i = 0; i < 4 * old.paintedRowCount() + 4; ++i)
            if (!same(old.text(i), text(&now, i))) return 1;
          for (uint32_t i = 0x40000000; i <= 0x40000020; ++i)
            if (!same(old.text(i), text(&now, i))) return 1;
          XpUiCommand bar{};
          bar.rect = {12, int16_t(seed + 25), 300, 14};
          bar.resource = 0x80000003;
          XpUiScene scene{};
          scene.commands = &bar;
          scene.command_count = 1;
          auto a = old.progressRegion(scene, 21);
          auto b = region(kind, &scene, false);
          if (argc > 1 && argv[1][0] == 'h') ++b.h;
          if (memcmp(&a, &b, sizeof(a))) return 1;
          XpUiCommand bars[] = {bar, bar};
          bars[0].font = seed ? 3 : -1;
          bars[1].font = 99;
          bars[1].rect.y += 17;
          scene.commands = bars;
          scene.command_count = 2;
          BaseTheme::logged.clear();
          a = frozen::xp_update_progress(&old, &scene, 21);
          const auto logged = BaseTheme::logged;
          BaseTheme::logged.clear();
          if (argc > 1 && argv[1][0] == 'p') ++bars[1].font;
          b = region(kind, &scene, true);
          if (memcmp(&a, &b, sizeof(a)) || logged != BaseTheme::logged) return 1;
          XpUiCommand commands[2]{};
          commands[0].kind = XP_UI_CLEAR;
          commands[1] = bar;
          for (unsigned last : {0u, 9u, 10u, 41u, 100u, 101u}) {
            for (uint16_t count : {1, 2}) {
              for (uint8_t refresh : {XP_UI_NONE, XP_UI_FAST}) {
                scene.commands = commands;
                scene.command_count = count;
                scene.refresh = refresh;
                auto copy = scene;
                s.last_percent = last;
                now.next.last_percent = old.next.last_percent = 42;
                measured = old.region = {};
                renderer.commands = -1;
                const auto result = frozen::xp_update_buffered(&old, &scene);
                const auto drawn = renderer.commands;
                renderer.commands = -1;
                if (buffered(&now, &s, &copy, &now.next, &measured) != result || scene.refresh != copy.refresh ||
                    old.next.last_percent != now.next.last_percent || drawn != renderer.commands ||
                    (result == 1 && memcmp(&old.region, &measured, sizeof(measured))))
                  return 1;
              }
            }
          }
          finish(&now);
        }
}
