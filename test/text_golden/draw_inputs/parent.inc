// J5G 9535fc97a, extracted by draw_inputs/check.py with C linkage removed.
void sampleUtilityFacts(const GfxRenderer& renderer, const MappedInputManager& input, XpUiUtilityFacts& facts) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto scale = uiScaleSpec();
  int top = 0, right = 0, bottom = 0, left = 0;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  facts = {};
  facts.width = renderer.getScreenWidth();
  facts.height = renderer.getScreenHeight();
  facts.top = top;
  facts.right = right;
  facts.bottom = bottom;
  facts.left = left;
  facts.edge_buttons = gpio.hasEdgeSideButtons();
  auto& l = facts.metrics;
  l.body_font = scale.bodyFontId;
  l.small_font = scale.smallFontId;
  l.title_font = scale.titleFontId;
  l.readout_font = NOTOSANS_18_FONT_ID;
  l.top_padding = m.topPadding;
  l.header_height = m.headerHeight;
  l.spacing = m.verticalSpacing;
  l.hints_height = m.buttonHintsHeight;
  l.home_top_padding = m.homeTopPadding;
  l.battery_height = m.batteryHeight;
  l.popup_padding = m.optionPopupInnerPadding;
  l.popup_gap = m.optionPopupItemSpacing;
  l.popup_side_margin = m.optionPopupDialogSideMargin;
  l.selection_padding = m.optionPopupSelectionVPadding;
  l.popup_radius = m.popupCornerRadius;
  l.popup_border = m.popupFrameThickness;
  l.row_radius = m.listRowRadius;
  l.selection = m.listSelectionStyle;
  l.control_radius = m.controlRadius;
  l.capsule_radius = m.capsuleRadius;
  l.sheet_radius = m.sheetRadius;
  l.body_bold = m.listTitleBold;
  l.touch = input.hasTouch();
}

void sampleReaderChildTheme(const GfxRenderer& renderer, XpUiReaderTheme& theme, XpUiReaderThemeFacts& facts,
                            const bool toolbar) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto fonts = uiScaleSpec();
  theme = {};
  theme.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  theme.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                static_cast<int16_t>(safe.height)};
  theme.body_font = fonts.bodyFontId;
  theme.small_font = fonts.smallFontId;
  theme.title_font = fonts.titleFontId;
  theme.fixed_title_font = UI_12_FONT_ID;
  facts.help_font = UI_10_FONT_ID;
  facts.bookmark_help_font = SMALL_FONT_ID;
  theme.row_min = m.listRowHeight;
  theme.row_gap = m.listRowGap;
  theme.row_inset = m.listInset;
  theme.row_padding = m.listSidePadding;
  theme.scroll_width = m.listScrollWidth;
  theme.top_padding = m.topPadding;
  theme.header_height = m.headerHeight;
  theme.spacing = m.verticalSpacing;
  theme.tab_height = m.tabBarHeight;
  theme.header_padding = m.headerSidePadding;
  facts.body_line_height = 0;  // The caller fills font metrics from its font owner.
  theme.control_radius = m.controlRadius;
  theme.sheet_radius = m.sheetRadius;
  theme.row_radius = m.listRowRadius;
  theme.selection = m.listSelectionStyle;
  theme.scroll_left = m.listScrollSide;
  theme.title_bold = m.listTitleBold;
  theme.touch = BoardConfig::hasTouch();
  theme.orientation = renderer.getOrientation();
  if (toolbar) {
    int top = 0, right = 0, bottom = 0, left = 0;
    renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
    // For a toolbar the Rust consumer takes the four oriented insets.
    theme.safe = {static_cast<int16_t>(left), static_cast<int16_t>(top), static_cast<int16_t>(right),
                  static_cast<int16_t>(bottom)};
  }
}

auto theme_snapshot = [](XpAppTheme* theme, XpUiUtilityFacts* utility) {
  if (utility) {
    sampleUtilityFacts(*target, *mapped, *utility);
    return;
  }
  const auto& m = UITheme::getInstance().getMetrics();
  const auto& board = BoardConfig::ACTIVE;
  const auto fonts = uiScaleSpec();
  *theme = {};
  theme->screen = {0, 0, static_cast<int16_t>(target->getScreenWidth()),
                   static_cast<int16_t>(target->getScreenHeight())};
  theme->content = rect(UITheme::getContentArea(*target));
  theme->safe = rect(UITheme::getInstance().getScreenSafeArea(*target, true));
  theme->title_font = fonts.titleFontId;
  theme->small_font = fonts.smallFontId;
  theme->tiny_font = SMALL_FONT_ID;
  theme->body_font = fonts.bodyFontId;
  theme->top_padding = m.topPadding;
  theme->header_height = m.headerHeight;
  theme->home_top = m.homeTopPadding;
  theme->tile_height = m.homeCoverTileHeight;
  theme->cover_height = m.homeCoverHeight;
  theme->side_padding = m.contentSidePadding;
  theme->spacing = m.verticalSpacing;
  theme->menu_top = m.homeMenuTopOffset;
  theme->menu_height = m.menuRowHeight;
  theme->menu_gap = m.menuSpacing;
  theme->hints_height = m.buttonHintsHeight;
  theme->scroll_width = m.scrollBarWidth;
  theme->scroll_offset = m.scrollBarRightOffset;
  theme->header_side = m.headerSidePadding;
  theme->battery_height = m.batteryBarHeight;
  theme->corner = board.cornerRadius;
  theme->tab_height = m.coverGridTabBarHeight;
  theme->tab_height_pct = board.tabBarHeightPct;
  theme->tab_width_pct = board.tabBarWidthPct;
  theme->tab_offset = board.tabBarOffsetY;
  theme->theme = GUI.homeThemeKind();
  theme->continue_in_menu = m.homeContinueReadingInMenu;
  theme->columns = m.homeRecentBooksCount;
  theme->touch = BoardConfig::hasTouch();
  theme->body_bold = m.listTitleBold;
  theme->inverted = display.isInverted();
};

auto language = []() -> uint8_t { return static_cast<uint8_t>(I18N.getLanguage()); };

auto popup_facts = [](XpAppPopupFacts* out) {
  const auto& m = UITheme::getInstance().getMetrics();
  *out = {};
  out->layout.screen = {0, 0, static_cast<int16_t>(target->getScreenWidth()),
                        static_cast<int16_t>(target->getScreenHeight())};
  out->layout.font = UI_12_FONT_ID;
  out->layout.margin_x = m.popupMarginX;
  out->layout.margin_y = m.popupMarginY;
  out->layout.frame = m.popupFrameThickness;
  out->layout.radius = m.popupCornerRadius;
  out->layout.text_y = m.popupTextBaselineOffsetY;
  out->layout.top_ratio = m.popupTopOffsetRatio;
  out->layout.bold = m.popupTextBold;
  out->layout.inverted = m.popupTextInverted;
  out->progress_height = m.popupProgressBarHeight;
  out->progress_outline = m.popupProgressDrawOutline;
  out->progress_clamp = m.popupProgressClampPercent;
  out->progress_fill_black = m.popupProgressFillInverted;
  out->progress_outline_black = m.popupProgressOutlineInverted;
};

static void sampleButtonHints(const void* native, XpButtonHintFacts* out) {
  *out = {};
  out->height = UITheme::getInstance().getMetrics().buttonHintsHeight;
  if (!out->height) return;
  out->regular = UI_10_FONT_ID;
  out->small = SMALL_FONT_ID;
  out->theme = GUI.homeThemeKind();
  const auto buttons = MappedInputManager::frontButtonsInPhysicalOrder();
  std::copy(buttons.begin(), buttons.end(), out->buttons);
  const auto& settings = SETTINGS;
  out->roles[0] = settings.frontButtonBack;
  out->roles[1] = settings.frontButtonConfirm;
  out->roles[2] = settings.frontButtonLeft;
  out->roles[3] = settings.frontButtonRight;
  out->follow = settings.frontButtonFollowOrientation;
#if XP_UI_PREPARED_TEXT
  const auto* renderer = static_cast<const GfxRenderer*>(native);
  out->prepared = PreparedScreenText::preparingOrReplaying(*renderer);
  out->replaying = PreparedScreenText::replaying(*renderer);
#endif
}

void popupLayout(const GfxRenderer& renderer, XpUiDictionaryPopup* out) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  *out = {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          UI_12_FONT_ID,
          static_cast<int16_t>(metrics.popupMarginX),
          static_cast<int16_t>(metrics.popupMarginY),
          static_cast<int16_t>(metrics.popupFrameThickness),
          static_cast<int16_t>(metrics.popupCornerRadius),
          static_cast<int16_t>(metrics.popupTextBaselineOffsetY),
          metrics.popupTopOffsetRatio,
          static_cast<uint8_t>(metrics.popupTextBold),
          static_cast<uint8_t>(metrics.popupTextInverted),
          {0, 0}};
}

struct KeyboardEntryActivity {
  static XpUiKeyboardViewLayout viewLayout();
};

XpUiKeyboardViewLayout KeyboardEntryActivity::viewLayout() {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto content = UITheme::getContentArea(renderer);
  XpUiKeyboardViewLayout out{};
  out.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                static_cast<int16_t>(renderer.getScreenHeight())};
  out.content = {static_cast<int16_t>(content.x), static_cast<int16_t>(content.y), static_cast<int16_t>(content.width),
                 static_cast<int16_t>(content.height)};
  out.font = UI_12_FONT_ID;
  out.small_font = SMALL_FONT_ID;
  out.top_padding = m.topPadding;
  out.header_height = m.headerHeight;
  out.spacing = m.verticalSpacing;
  out.vertical_offset = m.keyboardVerticalOffset;
  out.key_spacing = m.keyboardKeySpacing;
  out.key_height = m.keyboardKeyHeight;
  out.hints_height = m.buttonHintsHeight;
  out.side_width = m.sideButtonHintsWidth;
  out.text_percent = m.keyboardTextFieldWidthPercent;
  out.field_normal = m.textFieldNormalThickness;
  out.field_cursor = m.textFieldCursorThickness;
  out.field_end = m.textFieldLineEndOffset;
  out.centered = m.keyboardCenteredText;
  out.touch = mappedInputManager.hasTouch();
  out.x3 = gpio.deviceIsX3();
  out.language = static_cast<uint8_t>(I18N.getLanguage());
  return out;
}

void xp_keyboard_snapshot(void*, XpUiKeyboardViewLayout* layout, uint16_t* configured, uint8_t* language) {
  if (layout) *layout = KeyboardEntryActivity::viewLayout();
  if (configured) *configured = SETTINGS.keyboardLayouts;
  if (language) *language = static_cast<uint8_t>(I18N.getLanguage());
}

bool xp_keyboard_rounded() { return SETTINGS.uiTheme == CrossPointSettings::ROUNDEDRAFF; }

int16_t xp_keyboard_sides(uint8_t* theme, bool* edge) {
  if (gpio.hasTouch()) return 0;
  *theme = GUI.homeThemeKind();
  *edge = gpio.hasEdgeSideButtons();
  return renderer.getScreenWidth();
}

static int bottomCornerClearance() {
  const auto& board = BoardConfig::ACTIVE;
  return board.bottomCornerRadius != 0 ? board.bottomCornerRadius : board.cornerRadius;
}

auto refresh = [](int16_t height) {
  refreshSharedUiThemeTokens(height);
  return bool(SETTINGS.libraryRecentOpenedOnly);
};

auto tabs = [](XpUiLibraryLayout* out) {
  auto& layout = *out;
  layout.theme.help_font = SMALL_FONT_ID;
  const auto& m = UITheme::getInstance().getMetrics();
  const auto& tokens = *sharedUiThemeCell().load(std::memory_order_acquire);
  const auto content = UITheme::getContentArea(renderer);
  layout.content = {static_cast<int16_t>(content.x), static_cast<int16_t>(content.y),
                    static_cast<int16_t>(content.width), static_cast<int16_t>(content.height)};
  layout.tabs = {layout.theme.screen,
                 layout.content,
                 layout.theme.body_font,
                 layout.theme.small_font,
                 static_cast<int16_t>(m.tabBarHeight),
                 static_cast<int16_t>(m.tabSpacing),
                 static_cast<int16_t>(m.contentSidePadding),
                 static_cast<int16_t>(std::max(1, m.headerUnderlineSize)),
                 static_cast<int16_t>(m.verticalSpacing),
                 m.tabPillFullSlot,
                 mappedInputManager.hasTouch(),
                 tokens.listRowRadius,
                 tokens.bodyText.bold,
                 {0, 0}};
  layout.hints_height = m.buttonHintsHeight;
  layout.corner = bottomCornerClearance();
};

auto counter = [](char* out, const char* format, int selected, int count) {
  snprintf(out, 32, format, selected, count);
};

uint8_t xp_transfer_layout(XpUiCalibreLayout* out) {
  out->screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                 static_cast<int16_t>(renderer.getScreenHeight())};
  out->font10 = UI_10_FONT_ID;
  out->font12 = UI_12_FONT_ID;
  out->small_font = SMALL_FONT_ID;
  return GUI.homeThemeKind();
}

int32_t xp_native_preview_hints() { return UITheme::getInstance().getMetrics().buttonHintsHeight; }

void xp_native_preview_sample(StatusPreviewSample* sample) {
  auto& facts = sample->facts;
  sample->layoutPercent = 0;
  if (facts.show_battery) {
    facts.battery_percent = powerManager.getBatteryPercentage();
    facts.charging = gpio.isUsbConnected();
    if (facts.show_battery_percent) sample->layoutPercent = facts.battery_percent;
  }
  facts.clock_valid = facts.clock_mode && halClock.isAvailable() &&
                      halClock.formatTime(reinterpret_cast<char*>(facts.clock), sizeof(facts.clock), facts.clock_12h);
}

uint8_t xp_native_list_style(int16_t* width) {
  *width = static_cast<int16_t>(renderer.getScreenWidth());
  return GUI.homeThemeKind();
}

void xp_native_list_status(HeaderSample* out) {
  auto& sample = *out;
  sample = {};
  sample.percentage = powerManager.getBatteryPercentage();
  sample.charging = gpio.isUsbConnected();
  if (SETTINGS.clockShowInHeader && halClock.isAvailable())
    halClock.formatTime(sample.clock, sizeof(sample.clock), SETTINGS.clockFormat == 1);
}

void xp_native_list_map_labels(const char* labels[4]) {
  const auto mapped = mappedInputManager.mapLabels(labels[0], labels[1], labels[2], labels[3]);
  labels[0] = mapped.btn1;
  labels[1] = mapped.btn2;
  labels[2] = mapped.btn3;
  labels[3] = mapped.btn4;
}
