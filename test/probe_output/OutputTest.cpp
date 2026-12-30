#include <cstdio>

#include "data.cpp"
#include "output.h"

extern "C" void beginTest() {
  startOutput();
  protect_data();
  std::puts("before");
  // Leave a partial block pending after crossing the buffer boundary.
  for (int i = 0; i < 10000; ++i) std::printf("line %d\n", i);
}

extern "C" void dataStop() {
  // Supply the address as the kernel would, without accessing that page.
  siginfo_t info{};
  info.si_addr = pages[0].base;
  missing(SIGBUS, &info, nullptr);
}

extern "C" void abortTest() { std::abort(); }
