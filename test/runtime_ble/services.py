"""Exercise the real boot table in both layouts without starting a radio."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
RADIO = ROOT / "lib/BlePageTurner"
# Keep the native initializer, including its pre-setup call to xp_ble_init.
runtime = (RADIO / "src/Runtime.cpp").read_text()
boot = runtime[:runtime.index('extern "C" void xp_ble_log')]
probe = r"""
namespace rust {
static const Services* bound;
extern "C" void xp_ble_init(const Services* table, Config*) { bound = table; }
}
}  // namespace bleturner

int main() {
  using namespace bleturner;
  const auto* s = rust::bound;
  if (!s || s->begin != port::begin || s->connect != port::connect || s->forget != port::forget) return 1;
  if (s->spawn != port::spawnStart) return 2;
  if (s->takeConnectFailure != port::takeConnectFailure) return 3;
  if (s->bondCount != port::bondCount || s->foundCount != port::foundCount || s->found != port::found) return 4;
  char error[] = "unchanged";
  if (s->spawn() || s->takeConnectFailure(error, sizeof(error)) || error[0] != 'u') return 5;
  return 0;
}
"""


def check(folder, flags, source, expected):
    cpp = folder / "boot.cpp"
    exe = folder / "boot"
    cpp.write_text(source + probe)
    subprocess.run([
        "c++", "-std=c++20", *flags, "-I", RADIO / "src", "-I", RADIO / "include",
        "-I", ROOT / "freeink-sdk/libs/network/BleKeyboardHost/include",
        cpp, RADIO / "src/NoRadio.cpp", "-o", exe,
    ], check=True)
    result = subprocess.run([exe], check=False)
    if result.returncode != expected:
        raise RuntimeError(f"{flags}: expected {expected}, got {result.returncode}")


with tempfile.TemporaryDirectory() as temp:
    for flags in ([], ["-DXP_APP_TEST"]):
        check(Path(temp), flags, boot, 0)
        # Same signature and same false result on NoRadio. Identity must still catch it.
        check(Path(temp), flags, boot.replace("port::spawnStart", "port::running"), 2)
        wrong_failure = boot.replace("port::takeConnectFailure", "[](char*, size_t) { return false; }")
        check(Path(temp), flags, wrong_failure, 3)
        print("PASS", flags or "shipping", "boot callbacks, rejected wrong spawn (2) and lost failure (3)")
