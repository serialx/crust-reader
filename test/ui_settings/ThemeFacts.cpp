// Appended by test_theme_selection.py to the native selection fixture.
// Columns 0..4 are C3. The last two show Grid with PSRAM and then hidden hints.
int main() {
  for (int column = 0; column < 7; ++column) {
    HalMemory::psram = column >= 5;
    hidden = column == 6;
    SETTINGS.uiTheme = column < 4 ? column : 4;
    UITheme ui;
    const auto& theme = ui.getTheme();
    std::printf("stored %d\npsram %d\nhidden %d\ngrid %d\nkind %d\nicons %d\nfill %d\n", SETTINGS.uiTheme,
                HalMemory::psram, hidden, UITheme::hasCoverGridHome(), theme.homeThemeKind(), theme.showsFileIcons(),
                theme.batteryFillStyle());
#include "fields.inc"
  }
}
