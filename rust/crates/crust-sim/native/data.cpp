// A missing data import must never masquerade as an empty table or a function.
// Each has a private inaccessible page. Only async-signal-safe calls in the fault path.
#include <sys/mman.h>
#include <unistd.h>

#include <csignal>
#include <cstdint>
#include <cstdlib>

#include "output.h"

namespace {
constexpr size_t span = 16384;
#define DATA(symbol)               \
  extern "C" {                     \
  alignas(span) char symbol[span]; \
  }
#include "data.inc"
#undef DATA
struct Page {
  char* base;
  const char* message;
  size_t size;
};
const Page pages[] = {
#define DATA(symbol) {symbol, "stop " #symbol "\n", sizeof("stop " #symbol "\n") - 1},
#include "data.inc"
#undef DATA
};

void missing(int signal, siginfo_t* info, void*) {
  for (const auto& page : pages) {
    if (uintptr_t(info->si_addr) - uintptr_t(page.base) < span) {
      flushOutput(page.message, page.size);
      _exit(86);
    }
  }
  flushOutput();
  _exit(128 + signal);
}
}  // namespace

extern "C" void protect_data() {
  struct sigaction action{};
  action.sa_sigaction = missing;
  action.sa_flags = SA_SIGINFO;
  sigfillset(&action.sa_mask);
  if (sigaction(SIGBUS, &action, nullptr) || sigaction(SIGSEGV, &action, nullptr)) std::abort();
  for (const auto& page : pages) {
    if (mprotect(page.base, span, PROT_NONE)) std::abort();
  }
}
