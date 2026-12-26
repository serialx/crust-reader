// Prints the facts that src/SettingsBoard.cpp reports for each board of one family.
#include <cstdio>
#include <string>

#include "SettingsBoard.inc"

int main(int, char** argv) {
  using namespace BoardConfig;
  const std::string family = argv[1];
  const auto print = [](const std::string& name) {
    table_test::probes = {hasPwmFrontlight() || hasI2cFrontlight(),
                          hasColorTemperatureFrontlight(),
                          FREEINK_DEVICE_PICCO,
                          true,
                          true,
                          CROSSPOINT_VECTOR_FONTS};
    const auto probes = xp_settings_board();
    unsigned bits = 0;
    for (unsigned i = 0; i <= XP_SETTINGS_CLOCK; ++i) bits |= unsigned{probes.present[i]} << i;
    if (bits != oldBoard()) std::abort();
    printf("%s %05x\n", name.c_str(), bits);
  };
#if FREEINK_DEVICE_X3
  selectDevice(Board::XteinkX3);
  print(family + "-x3");
  selectDevice(Board::XteinkX4);
#endif
  print(family);
}
