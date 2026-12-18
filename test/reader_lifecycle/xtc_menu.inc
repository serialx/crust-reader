// Exercise the real XTC loop through the gesture decision. Stop before
// loading chapter metadata or probing any page-turn input.
inline bool isTouchMenuGesture(const GfxRenderer& renderer, const MappedInputManager& input) {
  XpXtcMenu facts{};
  facts.input = inputServices(input);
  facts.width = renderer.getScreenWidth();
  facts.height = renderer.getScreenHeight();
  facts.gesture = SETTINGS.showReaderMenu;
  facts.touch_controls = SETTINGS.touchReaderControls;
  XpUiReaderBaseServices services{&facts, [](void*, uint8_t) -> uint32_t { return 0; }, [](void*, uint8_t, uint32_t) {},
                                  [](void*, uint8_t) -> uint32_t { return 0; },
                                  [](void* p, uint8_t cmd, int32_t phase, int32_t, void* data) -> uint32_t {
                                    if (cmd != XP_UI_READER_BASE_COMMAND_FORMAT_INPUT) return 0;
                                    auto& sample = *static_cast<XpXtcMenu*>(p);
                                    if (phase == XP_XTC_MENU_PROBE) {
                                      *static_cast<XpXtcMenu*>(data) = sample;
                                      return 1;
                                    }
                                    if (phase == XP_XTC_MENU_ROWS) sample.touch_menu = 1;
                                    return 0;
                                  }};
  xp_ui_reader_base_run(&services, XP_UI_READER_BASE_OPERATION_LOOP, 0, 0);
  return facts.touch_menu;
}
