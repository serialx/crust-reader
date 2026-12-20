"""Test live front-edge sampling and the frozen wizard with input/storage stubs."""

from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
source = (ROOT / "test/ui_settings/native_oracle/ButtonRemapActivity.cpp.txt").read_text()
from rust_host import rust_link_flags

loop = source[source.index("void ButtonRemapActivity::loop()"):source.index("const char* ButtonRemapActivity::roleName")]
mapped = (ROOT / "src/MappedInputManager.cpp").read_text()
start = mapped.index("std::array<uint8_t, 4> MappedInputManager::frontButtonsInPhysicalOrder()")
sampling = mapped[start:mapped.index("\n}", mapped.index("int MappedInputManager::getPressedFrontButton()", start)) + 2]
harness = r"""
#include <xp_ui_settings.h>
#include <cassert>
#include <initializer_list>
#include <array>
namespace physical {
struct BoardConfig {
  static inline bool onePage;
  static bool isOnePage() { return onePage; }
};
struct HalGPIO {
  enum { BTN_BACK, BTN_CONFIRM, BTN_LEFT, BTN_RIGHT };
  unsigned edges;
  bool wasPressed(unsigned i) const { return edges & (1u << i); }
};
struct MappedInputManager {
  HalGPIO gpio;
  static std::array<uint8_t, 4> frontButtonsInPhysicalOrder();
  int getPressedFrontButton() const;
};
""" + sampling + r"""
void check() {
  for (bool onePage : {false, true}) {
    BoardConfig::onePage = onePage;
    const std::array<uint8_t, 4> normal{0, 1, 2, 3}, one{0, 2, 3, 1};
    assert(MappedInputManager::frontButtonsInPhysicalOrder() == (onePage ? one : normal));
    for (unsigned edges = 0; edges < 16; ++edges) {
      MappedInputManager input{{edges}};
      assert(input.getPressedFrontButton() == (edges ? __builtin_ctz(edges) : -1));
    }
  }
}
}

constexpr unsigned long kErrorDisplayMs = 1500;
unsigned long now = 2000;
unsigned long millis() { return now; }
constexpr uint8_t kRoleCount = 4;
struct Settings {
  enum { FRONT_HW_BACK, FRONT_HW_CONFIRM, FRONT_HW_LEFT, FRONT_HW_RIGHT };
  int frontButtonBack = 1, frontButtonConfirm = 0, frontButtonLeft = 3, frontButtonRight = 2;
  int saves = 0;
  void saveToFile() { ++saves; }
} SETTINGS;
using CrossPointSettings = Settings;
struct MappedInputManager {
  enum class Button { Back, Confirm, Left, Right, Up, Down };
  bool pressed[6] = {}, released[6] = {}, held[6] = {};
  int rawFront = -1;
  bool wasPressed(Button b) const { return pressed[int(b)]; }
  bool wasReleased(Button b) const { return released[int(b)]; }
  bool isPressed(Button b) const { return held[int(b)]; }
  int getPressedFrontButton() const { return rawFront; }
};
struct ButtonRemapActivity {
  XpUiSettingsRemap remap{};
  ButtonRemapActivity() { xp_ui_settings_remap_init(&remap); }
  bool consumeRejectedInput() { return false; }
  bool rustSceneRejected() { return false; }
  void selectIndex(uint8_t) {}
  MappedInputManager mappedInput;
  int finishes = 0, updates = 0;
  void finish() { ++finishes; }
  void requestUpdate() { ++updates; }
  void loop();
};
struct RenderLock { explicit RenderLock(ButtonRemapActivity&) {} };
""" + loop + r"""
void expectMapping(int back, int confirm, int left, int right) {
  assert(SETTINGS.frontButtonBack == back);
  assert(SETTINGS.frontButtonConfirm == confirm);
  assert(SETTINGS.frontButtonLeft == left);
  assert(SETTINGS.frontButtonRight == right);
}
int main() {
  physical::check();
  using Button = MappedInputManager::Button;
  for (const auto side : {Button::Up, Button::Down}) {
    SETTINGS = Settings{};
    ButtonRemapActivity wizard;
    wizard.mappedInput.pressed[int(side)] = true;
    wizard.mappedInput.held[int(side)] = true;
    wizard.loop();
    assert(wizard.finishes == 0 && SETTINGS.saves == 0);
    wizard.mappedInput.pressed[int(side)] = false;
    for (int i = 0; i < 100; ++i) wizard.loop();
    assert(wizard.finishes == 0 && SETTINGS.saves == 0);
    wizard.mappedInput.held[int(side)] = false;
    wizard.mappedInput.released[int(side)] = true;
    wizard.loop();
    assert(wizard.finishes == 1);
    assert(SETTINGS.saves == (side == Button::Up ? 1 : 0));
    assert(SETTINGS.frontButtonBack == (side == Button::Up ? 0 : 1));
    assert(SETTINGS.frontButtonConfirm == (side == Button::Up ? 1 : 0));
    assert(SETTINGS.frontButtonLeft == (side == Button::Up ? 2 : 3));
    assert(SETTINGS.frontButtonRight == (side == Button::Up ? 3 : 2));
  }
  // The final raw assignment may currently have any logical role.
  for (int logical = 0; logical < 4; ++logical) {
    SETTINGS = Settings{};
    ButtonRemapActivity wizard;
    for (int raw = 0; raw < 4; ++raw) {
      wizard.mappedInput.rawFront = raw;
      wizard.mappedInput.held[logical] = true;
      wizard.loop();
      wizard.mappedInput.rawFront = -1;
      if (raw < 3) wizard.mappedInput.held[logical] = false;
    }
    assert(wizard.remap.step == 4 && wizard.finishes == 0);
    expectMapping(1, 0, 3, 2);
    for (int i = 0; i < 100; ++i) wizard.loop();
    assert(SETTINGS.saves == 0 && wizard.finishes == 0);
    expectMapping(1, 0, 3, 2);
    wizard.mappedInput.held[logical] = false;
    wizard.mappedInput.released[logical] = true;
    wizard.loop();
    assert(SETTINGS.saves == 1 && wizard.finishes == 1);
    expectMapping(0, 1, 2, 3);
    // A valid completed mapping has four distinct raw indices.
    for (int i = 0; i < 4; ++i) assert(wizard.remap.mapping[i] == i);
  }
  // Side actions must survive either release order, before or after the last assignment.
  for (const auto side : {Button::Up, Button::Down}) {
    for (bool frontReleasedFirst : {false, true}) {
      for (int assignments : {1, 4}) {
        for (int logical = 0; logical < 4; ++logical) {
          SETTINGS = Settings{};
          ButtonRemapActivity wizard;
          const int mapping[] = {2, 3, 0, 1};
          for (int i = 0; i < assignments; ++i) {
            wizard.mappedInput.rawFront = mapping[i];
            wizard.mappedInput.held[logical] = true;
            wizard.loop();
            wizard.mappedInput.rawFront = -1;
            if (i + 1 < assignments) wizard.mappedInput.held[logical] = false;
          }
          wizard.mappedInput.held[int(side)] = true;
          wizard.loop();
          assert(wizard.finishes == 0 && SETTINGS.saves == 0);
          if (frontReleasedFirst) {
            wizard.mappedInput.held[logical] = false;
            wizard.loop();
            assert(wizard.finishes == 0 && SETTINGS.saves == 0);
          }
          wizard.mappedInput.held[int(side)] = false;
          wizard.mappedInput.released[int(side)] = true;
          // A warning expiring in the same frame must not discard the side action.
          wizard.remap.error_until = now - 1;
          wizard.remap.error = 1;
          wizard.loop();
          wizard.mappedInput.released[int(side)] = false;
          expectMapping(1, 0, 3, 2);
          if (!frontReleasedFirst) {
            for (int i = 0; i < 100; ++i) wizard.loop();
            assert(wizard.finishes == 0 && SETTINGS.saves == 0);
            // The first side action wins while the same front gesture is pending.
            const auto other = side == Button::Down ? Button::Up : Button::Down;
            wizard.mappedInput.released[int(other)] = true;
            wizard.loop();
            wizard.mappedInput.released[int(other)] = false;
            wizard.mappedInput.held[logical] = false;
          }
          wizard.loop();
          assert(wizard.finishes == 1);
          assert(SETTINGS.saves == (side == Button::Up ? 1 : 0));
          if (side == Button::Up) expectMapping(0, 1, 2, 3);
          else expectMapping(1, 0, 3, 2);
        }
      }
    }
  }
  ButtonRemapActivity duplicate;
  duplicate.mappedInput.rawFront = 2;
  duplicate.loop();
  duplicate.loop();
  assert(duplicate.remap.step == 1 && duplicate.finishes == 0);
  assert(duplicate.remap.error == 1);
  assert(duplicate.remap.error_until == now + kErrorDisplayMs);
  assert(duplicate.remap.error_until > now);
  ButtonRemapActivity sameRole;
  sameRole.remap.step = 2;
  sameRole.remap.mapping[2] = 3;
  sameRole.mappedInput.rawFront = 3;
  sameRole.loop();
  assert(sameRole.remap.step == 3 && !sameRole.remap.error);
}
"""

with tempfile.TemporaryDirectory(prefix="button-remap-release-") as directory:
    path = Path(directory)
    (path / "test.cpp").write_text(harness)
    subprocess.run(["c++", "-std=c++20",
                    str(path / "test.cpp"), *rust_link_flags(), "-o", str(path / "test")], check=True)
    subprocess.run([str(path / "test")], check=True)
print("Button remapping release tests passed")
