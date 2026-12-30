#pragma once

#include <sys/wait.h>
#include <unistd.h>

#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iterator>

// Enter at the start of single-threaded main. Only a fresh child returns to
// the oracle. Normal exit (including destructors and sanitizers) stays intact.
inline void forkCases(int& argc, char**& argv) {
  if (argc != 4 || std::strcmp(argv[1], "--fork-cases") != 0) return;
  const int out = std::atoi(argv[2]);
  const int err = std::atoi(argv[3]);
  static char request[65536];
  static char* args[128];
  args[0] = argv[0];
  unsigned size;
  while (std::fread(&size, sizeof(size), 1, stdin)) {
    // fork_cases.py sends a directory followed by NUL-terminated arguments.
    if (!size || size > sizeof(request) || std::fread(request, 1, size, stdin) != size || request[size - 1])
      std::exit(2);
    argc = 1;
    for (char* p = request + std::strlen(request) + 1; p < request + size; p += std::strlen(p) + 1) {
      if (argc + 1 == int(std::size(args))) std::exit(2);
      args[argc++] = p;
    }
    args[argc] = nullptr;
    const pid_t child = fork();
    if (child < 0) std::exit(2);
    if (!child) {
      if (chdir(request) || dup2(out, STDOUT_FILENO) < 0 || dup2(err, STDERR_FILENO) < 0) std::_Exit(2);
      argv = args;
      return;
    }
    int status;
    while (waitpid(child, &status, 0) < 0) {
      if (errno != EINTR) std::exit(2);
    }
    std::printf("%d\n", status);
    if (std::fflush(stdout)) std::exit(2);
  }
  std::exit(std::ferror(stdin) ? 2 : 0);
}
