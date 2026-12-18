// Use the SDK dialog on one side and the live Rust painter on the other.
// A patterned parent makes an unintended clear outside the dialog visible.
namespace fui = freeink::ui;
struct OptionFixture {
  const char* title;
  fui::Rect card;
  int16_t step;
  int first;
  int visible;
  int rows = 0;
  bool published = false;
};
struct OptionAccess {
  int32_t (*begin)(OptionFixture*, int16_t, XpAppText*, XpUiRect*);
  int32_t (*window)(OptionFixture*, XpUiRect, int32_t, int32_t*);
  XpAppText (*row)(OptionFixture*, XpUiRect, int32_t, bool, uint8_t*);
  void (*publish)(OptionFixture*);
};
extern "C" void xp_epub_test_options(const XpAppResources*, OptionFixture*, const OptionAccess*);
static constexpr const char* labels[] = {"Off", "1", "3", "A very long option with several words", "12"};
static XpAppText borrowed(const char* value) { return {reinterpret_cast<const uint8_t*>(value), strlen(value)}; }
static bool rounded;
static void compareOptions(Side& native, Side& rust) {
  target = &rust.renderer;
  auto services = appTestResources();
  static const XpAppResources* current;
  current = &services;
  services.text_draw = [](const XpUiCommand* c, XpUiRect clip, XpAppText text) {
    xp_app_test_text_paint(current, c, clip, text);
  };
  services.text_width = [](XpAppText text, int32_t font, uint8_t style) -> int32_t {
    std::string line(reinterpret_cast<const char*>(text.data), text.len);
    return target->getTextWidth(font, line.c_str(), static_cast<EpdFontFamily::Style>(style));
  };
  services.line_height = [](int32_t font) -> int32_t { return target->getLineHeight(font); };
  services.theme_snapshot = [](XpAppTheme*, XpUiUtilityFacts* facts) {
    *facts = {};
    facts->width = target->getScreenWidth();
    facts->height = target->getScreenHeight();
    auto& l = facts->metrics;
    l.body_font = UI_12_FONT_ID;
    l.popup_padding = 12;
    l.popup_gap = 5;
    l.selection_padding = 6;
    l.popup_radius = rounded ? 10 : 0;
    l.popup_border = 2;
    l.row_radius = rounded ? 8 : 0;
  };
  const OptionAccess options{
      [](OptionFixture* f, int16_t, XpAppText* title, XpUiRect* safe) -> int32_t {
        *title = borrowed(f->title);
        *safe = {8, 6, 300, f->card.height};
        return std::size(labels);
      },
      [](OptionFixture* f, XpUiRect r, int32_t count, int32_t* selected) -> int32_t {
        assert(r.x == f->card.x && r.y == f->card.y && r.w == f->card.width && r.h == f->card.height);
        assert(count == f->visible);
        *selected = 2;
        return f->first;
      },
      [](OptionFixture* f, XpUiRect row, int32_t index, bool selected, uint8_t* state) {
        assert(index == f->first + f->rows && selected == (index == 2) && !f->published);
        assert(row.y == f->card.bottom() - 12 - (f->visible - f->rows) * f->step + 5);
        ++f->rows;
        *state = selected ? (f->first ? 2 : 1) : 0;
        return borrowed(labels[index]);
      },
      [](OptionFixture* f) {
        assert(f->rows == f->visible);
        f->published = true;
      }};
  for (int orientation = 0; orientation < 4; ++orientation) {
    native.orient(orientation);
    rust.orient(orientation);
    for (bool pill : {false, true}) {
      rounded = pill;
      for (int first : {0, 1}) {
        for (const char* title :
             {"Orientation", "1", "اتجاه الصفحة", "Auto turn pages per minute", "  Page  direction  ", "Wrap\nthis",
              "Long name that will wrap and exceed the two line limit"}) {
          native.display.pixels.fill(0x69);
          rust.display.pixels.fill(0x69);
          fui::GfxRendererTarget sdk(native.renderer);
          sdk.setFont(fui::GfxRendererTarget::FONT_BODY, UI_12_FONT_ID);
          const auto device = sdk.deviceContext();
          fui::InteractionBuffer<17> hits;
          const fui::InputSnapshot empty{};
          fui::Frame<17> frame(sdk, device, empty, hits);
          fui::DialogOption rows[std::size(labels)];
          for (int i = 0; i < int(std::size(labels)); ++i)
            rows[i] = {labels[i], 1, int16_t(i),
                       i == 2 ? (first ? fui::StateActive : fui::StateFocused) : fui::StateNormal};
          fui::OptionDialogProps props;
          props.title = title;
          props.titleText.font = props.buttonText.font = fui::GfxRendererTarget::FONT_BODY;
          props.titleText.align = fui::TextAlign::Center;
          props.titleText.bold = true;
          props.titleText.maxLines = 2;
          props.padding = {12, 12, 12, 12};
          props.gap = 5;
          props.styles = fui::defaultPopupStyles();
          props.styles.normal.border = fui::Paint::solid(fui::Color::Black);
          props.styles.normal.borderWidth = 2;
          if (pill) {
            props.styles.normal.radius = 10;
            props.buttonStyles = fui::defaultButtonStyles();
            props.buttonStyles.focused = props.buttonStyles.selected;
            fui::setStyleRadius(props.buttonStyles, 8);
          }
          props.verticalOptions = true;
          props.options = rows + first;
          props.optionCount = std::size(rows) - 2 * first;
          props.buttonHeight = sdk.lineHeight(props.buttonText.font) + 12;
          auto h = fui::optionDialogHeight(sdk, props, 225);
          auto card = fui::centeredRect({8, 6, 300, h}, {225, h});
          fui::optionDialog(frame, card, props);
          OptionFixture f{title, card, int16_t(props.buttonHeight + props.gap), first, props.optionCount};
          if (first) {
            const int16_t track = props.optionCount * f.step - props.gap;
            const int16_t thumb = track * props.optionCount / std::size(labels);
            const int16_t top = card.bottom() - 12 - track;
            const int16_t x = card.right() - 8;
            sdk.fill({x, top, 4, track}, fui::Paint::dither(fui::Color::LightGray));
            sdk.fill({x, int16_t(top + (track - thumb) / 2), 4, thumb}, fui::Paint::solid(fui::Color::Black));
          }
          xp_epub_test_options(&services, &f, &options);
          assert(f.published);
          compare(native.display.pixels, rust.display.pixels, title, comparisons);
          if (first && strcmp(title, "Orientation") == 0) {
            checkPageTargetBands(rust, native.display.pixels, bandOverride, [&] {
              f.rows = 0;
              f.published = false;
              xp_epub_test_options(&services, &f, &options);
              assert(f.published);
            });
          }
        }
      }
    }
  }
}
