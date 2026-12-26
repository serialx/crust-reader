// Geometry and reader reservations with real Settings reload and installation.
// Asymmetric synthetic insets expose all four edge choices, including side-only hints.
#include <algorithm>
#include <cstring>

struct GfxRenderer {
  enum class Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  int width, height, angle;
  Orientation getOrientation() const { return static_cast<Orientation>(angle); }
  int getScreenWidth() const { return angle % 2 ? width : height; }
  int getScreenHeight() const { return angle % 2 ? height : width; }
  void getOrientedViewableTRBL(int* top, int* right, int* bottom, int* left) const {
    constexpr int sides[] = {2, 3, 7, 11};
    *top = sides[angle];
    *right = sides[(angle + 1) % 4];
    *bottom = sides[(angle + 2) % 4];
    *left = sides[(angle + 3) % 4];
  }
};

namespace BoardConfig {
static bool a4;
bool isEegoA4() { return a4; }
constexpr struct {
  struct {
    int bottom;
  } viewableInsets;
  int statusBarOffsetY;
} ACTIVE{{7}, 3};
}  // namespace BoardConfig

UITheme UITheme::instance;
#include "family.inc"

static void area(Rect r) { std::printf(" %d %d %d %d", r.x, r.y, r.width, r.height); }

int main() {
  auto& ui = UITheme::getInstance();
  RenderLock::writer = &ui;
  for (auto name : {"/", "folder/book.epub/", "EPUB", ".epub", "a.EpuB", "b.xtc", "b.XTCH", "c.TXT", "a.Md",
                    "a.markdown", "a.bmp", "d.PNG", "a.JPG", ".jpeg", "a.gif", "é.epub.bak", "x"}) {
    std::printf("icon %s %d\n", name, int(UITheme::getFileIcon(name)));
  }
  for (int psram : {0, 1}) {
    HalMemory::psram = psram;
    for (unsigned choice : {0, 1, 2, 3, 4, 0}) {
      SETTINGS.uiTheme = choice;
      for (bool hot : {true, false}) {
        ThemeAllocation::requests = 0;
        xp_settings_shell_theme_reload(hot);
        assert(!ui.themeChangePending() && SETTINGS.uiTheme == choice);
        const auto& theme = ui.getTheme();
        std::printf("install %d %u %d %d %d %d %d %d\n", psram, choice, hot, ThemeAllocation::requests,
                    theme.homeThemeKind(), theme.showsFileIcons(), theme.batteryFillStyle(),
                    UITheme::hasCoverGridHome());
        for (bool hide : {false, true}) {
          hidden = hide;
          const auto& m = ui.getMetrics();
          std::printf("metrics %d %d %d %d %d %d %d %d %d %d %d\n", m.listRowHeight, m.listInset, m.listRowGap,
                      m.buttonHintsHeight, m.popupCornerRadius, m.popupMarginX, m.popupMarginY,
                      m.statusBarVerticalMargin, m.progressBarMarginTop, m.batteryHeight, m.batteryWidth);
          for (int width : {792, 800}) {
            for (int angle = 0; angle < 4; ++angle) {
              GfxRenderer screen{width, width == 792 ? 528 : 480, angle};
              for (int mask = 0; mask < 4; ++mask) {
                std::printf("area %d %d %d", width, angle, mask);
                area(ui.getContentArea(screen));
                area(ui.getScreenSafeArea(screen, mask & 1, mask & 2));
                area(ui.getHeaderRect(screen, mask & 1, mask & 2));
                std::printf(" %d\n", UITheme::getStatusBarOffsetY(screen));
              }
            }
          }
          for (bool a4 : {false, true}) {
            BoardConfig::a4 = a4;
            for (int lanes = 0; lanes < 4; ++lanes) {
              SETTINGS.lanes = lanes;
              std::printf("reader %d %d %d %d %d\n", a4, lanes, ui.getStatusBarHeight(), ui.getProgressBarHeight(),
                          ui.getReaderStatusBarHeight());
            }
          }
        }
      }
    }
  }
}
