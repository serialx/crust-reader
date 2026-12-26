MappedInputManager::Button inputButton(uint32_t index) {
  using Button = MappedInputManager::Button;
  constexpr Button buttons[] = {Button::Back, Button::Confirm, Button::Left, Button::Right,
                                Button::Up,   Button::Down,    Button::Power};
  assert(index < std::size(buttons));
  return buttons[index];
}
