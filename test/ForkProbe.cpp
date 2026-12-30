#include <sys/file.h>

#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "ForkCases.h"

int main(int argc, char** argv) {
  static int state;
  forkCases(argc, argv);
  ++state;
  if (argc == 1) return 17;
  if (std::strcmp(argv[1], "signal") == 0) std::raise(SIGTERM);
  if (std::strcmp(argv[1], "slow") == 0) {
    auto* file = std::fopen("running", "w");
    if (!file || flock(fileno(file), LOCK_EX) || std::fputs("ready", file) < 0 || std::fflush(file)) return 2;
    sleep(10);
    std::fclose(file);
    return 0;
  }
  if (std::strcmp(argv[1], "large") == 0) {
    for (int i = 0; i < 200000; ++i) std::putchar('x');
  } else {
    char cwd[4096];
    if (!getcwd(cwd, sizeof(cwd))) return 2;
    std::printf("%s %d %s %s", argv[1], state, std::getenv("PROBE"), cwd);
  }
  std::fflush(stdout);
  std::fputs("stderr", stderr);
}
