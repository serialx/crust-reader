#include "keyboard.inc"

void keyboardSlotTest() {
  auto* hardware = xp_keyboard_launch();
  check(hardware, "keyboard launch");
  xp_keyboard_text_lock(hardware, 1);
  xp_keyboard_text_lock(hardware, 0);
  xp_keyboard_release_launch(hardware);
  call("keyboard.release");

  // The C3 backing must fail before it can be lent to the renderer.
  if (!holdsKeyboard<uint32_t[13]>) unserved("narrow keyboard history");
}
