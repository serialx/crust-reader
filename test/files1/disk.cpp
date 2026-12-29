// Fault injection below SdFat. The firmware and the Mac adapter have no test switch.
#include <unistd.h>

static bool refuseRead;
static ssize_t scriptedRead(int fd, void* dst, size_t n, off_t pos) {
  if (refuseRead) {
    refuseRead = false;
    return -1;
  }
  return pread(fd, dst, n, pos);
}

#define pread scriptedRead
#include "../../rust/crates/crust-sim/native/card.cpp"
#undef pread

void interruptRead() { refuseRead = true; }
extern "C" void prepare() {
  mountCard("seed.img", false);
  check(volume.mkdir("/empty"), "empty folder");
  check(volume.mkdir("/cache/nested"), "nested folder");
  auto file = volume.open("/cache/nested/data", O_CREAT | O_WRONLY);
  check(file && file.write("x", 1) == 1 && file.close(), "cache file");
}

extern "C" void verifyFolders() { check(!volume.exists("/cache") && !volume.exists("/empty"), "folder removal"); }
