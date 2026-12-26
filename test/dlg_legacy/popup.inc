
template <class Widget>
static auto observe(int frame, bool fault = false) {
  Widget widget;
  int choice = -1;
  widget.show(
      "title", "body", 33, frame % 35, [](int, std::string& s) { s = "item"; },
      [&](int index) {
        choice = index;
        event(Choice);
      });
  widget.uiReady = frame & 16;
  widget.interactions.routed = {uint16_t((frame >> 5) % 3), 13};
  widget.interactions.active = 0;
  widget.interactions.hits[0] = {1, 7};
  widget.updateWindow(widget.selectedIndex, 5, 33);
  MappedInputManager input;
  input.pressed = {bool(frame & 1), bool(frame & 2)};
  input.released = {false, false, bool(frame & 4), bool(frame & 8)};
  input.snap = {bool(frame & 128), bool(frame & 256), bool(frame & 512), int16_t(frame & 1024 ? 1 : -1), 0};
  input.swipe = MappedInputManager::SwipeDir((frame >> 11) % 3);
  eventCount = 0;
  bool consumed = widget.handleInput(input, [] { event(Update); });
  int trace = 0;
  for (size_t i = 0; i < eventCount; ++i) trace = trace * 10 + events[i];
  return std::array<int, 8>{consumed,
                            widget.active,
                            widget.selectedIndex + int(fault),
                            choice,
                            trace,
                            widget.updateWindow(widget.selectedIndex, 5, 33),
                            int(widget.interactions.routes),
                            int(widget.followSelection)};
}
int main() {
  for (int frame = 0; frame < 8192; ++frame) {
    const auto expected = observe<LegacyOptions>(frame);
    assert(expected == observe<OptionPopup>(frame));
    assert(expected != observe<OptionPopup>(frame, true));
  }
  puts("8192 popup frames matched");
}
