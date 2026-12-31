// Exercise the probe's own refusal paths with values inside the lent buffer.
#include "../../rust/crates/crust-sim/native/file_checks.h"

#include <cstdio>
#include <cstdlib>
#include <string_view>

void check(bool ok, const char* reason) {
  if (!ok) {
    std::fprintf(stderr, "%s\n", reason);
    std::exit(1);
  }
}

int main(int argc, char** argv) {
  if (argc != 2) return 2;
  const std::string_view fault(argv[1]);
  checkRead(16, 8, 16, 8);
  checkRead(16, 16, 1, 0);
  checkRead(16, 0, 8, fault == "short" ? 7 : 8);
  checkSeek(8, fault == "offset" ? 9 : 8);
  struct Area {
    int x, y, width, height;
  } safe{0, 0, 528, 792};
  struct Rect {
    int x, y, w, h;
  } rect{0, 0, fault == "rectangle" ? 527 : 528, 792};
  checkRectangle(rect, safe);
}
