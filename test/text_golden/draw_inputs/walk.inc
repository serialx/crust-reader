// Compile this walk once with the frozen callbacks and once with the live ones.
// Record fields explicitly to exclude ABI padding.
void walk() {
  enter("app");
  XpAppTheme a{};
  theme_snapshot(&a, nullptr);
  save(a.screen);
  save(a.content);
  save(a.safe);
  save({a.title_font,     a.small_font,       a.tiny_font,    a.body_font,      a.top_padding,   a.header_height,
        a.home_top,       a.tile_height,      a.cover_height, a.side_padding,   a.spacing,       a.menu_top,
        a.menu_height,    a.menu_gap,         a.hints_height, a.scroll_width,   a.scroll_offset, a.header_side,
        a.battery_height, a.corner,           a.tab_height,   a.tab_height_pct, a.tab_width_pct, a.tab_offset,
        a.theme,          a.continue_in_menu, a.columns,      a.touch,          a.body_bold,     a.inverted});
  enter("language");
  save({language()});

  enter("utility");
  XpUiUtilityFacts u{};
  theme_snapshot(nullptr, &u);
  const auto& m = u.metrics;
  save({u.width,
        u.height,
        u.top,
        u.right,
        u.bottom,
        u.left,
        u.edge_buttons,
        m.body_font,
        m.small_font,
        m.title_font,
        m.readout_font,
        m.top_padding,
        m.header_height,
        m.spacing,
        m.hints_height,
        m.home_top_padding,
        m.battery_height,
        m.popup_padding,
        m.popup_gap,
        m.popup_side_margin,
        m.selection_padding,
        m.popup_radius,
        m.popup_border,
        m.row_radius,
        m.selection,
        m.control_radius,
        m.capsule_radius,
        m.sheet_radius,
        m.body_bold,
        m.touch});

  enter("popup");
  XpAppPopupFacts p{};
  popup_facts(&p);
  popup(p.layout);
  save({p.progress_height, p.progress_outline, p.progress_clamp, p.progress_fill_black, p.progress_outline_black});
  enter("lookup");
  XpUiDictionaryPopup d{};
  popupLayout(renderer, &d);
  popup(d);

  enter("library refresh");
  save({refresh(21 + frame.pass)});
  XpUiLibraryLayout library{};
  for (bool toolbar : {true, false}) {
    enter(toolbar ? "toolbar" : "child");
    auto& t = library.theme;
    XpUiReaderThemeFacts f{};
    sampleReaderChildTheme(renderer, t, f, toolbar);
    save(t.screen);
    save(t.safe);
    save({t.body_font,     t.small_font,  t.title_font,       t.fixed_title_font, t.row_min,
          t.row_gap,       t.row_inset,   t.row_padding,      t.scroll_width,     t.top_padding,
          t.header_height, t.spacing,     t.tab_height,       t.header_padding,   t.row_radius,
          t.selection,     t.scroll_left, t.title_bold,       t.control_radius,   t.sheet_radius,
          t.touch,         t.orientation, f.body_line_height, f.help_font,        f.bookmark_help_font});
  }
  enter("library tabs");
  // The layout reads the cell at this point, even if another publication intervened.
  if (frame.pass == 2) tokens = {39, {!frame.inverted}};
  tabs(&library);
  const auto& t = library.tabs;
  save(t.screen);
  save(t.safe);
  save(library.content);
  save({t.body_font, t.small_font, t.height, t.gap, t.side, t.divider, t.spacing, t.full, t.touch, t.radius, t.bold,
        library.hints_height, library.corner, library.theme.help_font});
  enter("counter");
  char out[32]{};
  counter(out, "%020d / %020d", 1345, 21000);
  for (char c : out) save({c});

  for (int mask = 0; mask < 8; ++mask) {
    enter("keyboard");
    XpUiKeyboardViewLayout k{};
    uint16_t configured = 0;
    uint8_t lang = 0;
    (xp_keyboard_snapshot)(nullptr, mask & 1 ? &k : nullptr, mask & 2 ? &configured : nullptr,
                           mask & 4 ? &lang : nullptr);
    save(k.screen);
    save(k.content);
    save({k.font,         k.small_font, k.top_padding,  k.header_height, k.spacing,      k.vertical_offset,
          k.key_spacing,  k.key_height, k.hints_height, k.side_width,    k.text_percent, k.field_normal,
          k.field_cursor, k.field_end,  k.centered,     k.touch,         k.x3,           k.language,
          configured,     lang});
  }
  enter("sides");
  bool edge = !frame.edge;
  uint8_t style = 99;
  const auto width = xp_keyboard_sides(&style, &edge);
  save({width, style, edge, xp_keyboard_rounded()});

  enter("transfer");
  XpUiCalibreLayout x{};
  save({xp_transfer_layout(&x)});
  save(x.screen);
  save({x.font10, x.font12, x.small_font});
  enter("list");
  int16_t w = 0;
  save({xp_native_list_style(&w), w});
  HeaderSample h{};
  xp_native_list_status(&h);
  save({h.percentage, h.charging});
  for (char c : h.clock) save({c});

  enter("preview");
  save({xp_native_preview_hints()});
  StatusPreviewSample preview{};
  auto& f = preview.facts;
  f.show_battery = frame.pass != 1;
  f.show_battery_percent = frame.touch;
  f.clock_mode = frame.pass != 0;
  f.clock_12h = frame.inverted;
  xp_native_preview_sample(&preview);
  save({preview.layoutPercent, f.battery_percent, f.charging, f.clock_valid});
  for (auto c : f.clock) save({c});

  enter("labels");
  const char* names[]{"B", "C", "P", "N"};
  xp_native_list_map_labels(names);
  for (auto label : names) save({*label});
  // Duplicate all four roles. Back wins and every unassigned ID maps to "".
  const auto original = SETTINGS;
  SETTINGS.frontButtonConfirm = SETTINGS.frontButtonLeft = SETTINGS.frontButtonRight = SETTINGS.frontButtonBack;
  const char* repeated[]{"B", "C", "P", "N"};
  xp_native_list_map_labels(repeated);
  for (auto label : repeated) save({*label});
  SETTINGS = original;
  enter("hints");
  XpButtonHintFacts facts{};
  sampleButtonHints(&renderer, &facts);
  save({facts.regular, facts.small, facts.theme, facts.height, facts.follow, facts.prepared, facts.replaying});
  for (auto button : facts.buttons) save({button});
  for (auto role : facts.roles) save({role});
}
