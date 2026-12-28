"""Physical button sampling. Remap decisions run in settings_visits.rs."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
mapped = (ROOT / "src/MappedInputManager.cpp").read_text()
start = mapped.index("std::array<uint8_t, 4> MappedInputManager::frontButtonsInPhysicalOrder()")
sampling = mapped[start:mapped.index("\n}", mapped.index("int MappedInputManager::getPressedFrontButton()", start)) + 2]
harness = r"""
#include <cstdint>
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

int main() { physical::check(); }
"""
with tempfile.TemporaryDirectory() as folder:
    binary = Path(folder) / "sample"
    subprocess.run(["c++", "-std=c++20", "-x", "c++", "-", "-o", binary], text=True, input=harness, check=True)
    subprocess.run([binary], check=True)
