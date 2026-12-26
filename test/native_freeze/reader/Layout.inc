struct BootMetrics {
  int16_t width, height, side, top, header, spacing;
};
struct StatusLayout {
  int16_t width, bottomEdge, top, bar;
  uint8_t mode, title;
};
extern "C" Fonts trace_fonts() { return uiScaleSpec(); }
extern "C" bool xp_panel_has_touch() { return mappedInputManager.hasTouch(); }
extern "C" BootMetrics trace_boot();
static auto xp_boot_metrics = trace_boot;
extern "C" void selection_layout(XpUiSelectionLayout*);
extern "C" void koLayout(XpKoLayout*, int, bool);
extern "C" void status(StatusLayout*);
extern "C" void trace_chapters(XpUiXtcLayout*);
extern "C" void filesLayout(XpUiFileLayout*, bool*, bool*);
void chapters(XpUiXtcLayout* out, const char** hints) {
  if (hints)
    fileLabels(hints);
  else
    trace_chapters(out);
}
