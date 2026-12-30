// The single-threaded probe interleaves C stdio with crust_sys::trace, which
// calls write directly even from the Rust allocator. Both feed one fixed buffer.
#include "output.h"

#include <dlfcn.h>
#include <unistd.h>

#include <atomic>
#include <cerrno>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace {
char buffer[64 * 1024];
std::atomic<size_t> pending{};
static_assert(decltype(pending)::is_always_lock_free);
FILE* original;
sigset_t signals;

// Bind before installing handlers. An early write from a static constructor
// can also arrive before main.
decltype(&write) systemWrite;
void bindWrite() {
  systemWrite = reinterpret_cast<decltype(&write)>(dlsym(RTLD_NEXT, "write"));
  if (!systemWrite) _exit(1);
}

void writeAll(const char* data, size_t size) {
  for (size_t sent = 0; sent < size;) {
    auto n = systemWrite(STDOUT_FILENO, data + sent, size - sent);
    if (n < 0 && errno == EINTR) continue;
    if (n <= 0) _exit(1);
    sent += n;
  }
}

void drain() {
  writeAll(buffer, pending.load(std::memory_order_acquire));
  pending.store(0, std::memory_order_release);
}

void append(const char* data, size_t size) {
  while (size) {
    auto used = pending.load(std::memory_order_relaxed);
    if (used == sizeof(buffer)) {
      flushOutput();
      used = 0;
    }
    const auto space = sizeof(buffer) - used;
    const auto count = size < space ? size : space;
    std::memcpy(buffer + used, data, count);
    // A handler sees only the completed prefix, even during this copy.
    pending.store(used + count, std::memory_order_release);
    data += count;
    size -= count;
  }
}

int capture(void*, const char* data, int size) {
  append(data, size);
  return size;
}

void finish() {
  // Earlier static objects can still print during teardown.
  flushOutput();
  auto* stream = stdout;
  stdout = original;
  original = nullptr;
  std::fclose(stream);
}

void terminate(int signal) {
  drain();
  // SA_RESETHAND restores the default disposition. Keep the signal status.
  kill(getpid(), signal);
}
}  // namespace

extern "C" ssize_t write(int fd, const void* data, size_t size) {
  if (!systemWrite) bindWrite();
  if (fd != STDOUT_FILENO || !original) return systemWrite(fd, data, size);
  append(static_cast<const char*>(data), size);
  return size;
}

void flushOutput(const char* tail, size_t size) {
  // A signal in the middle of a short write must never resend its prefix.
  sigset_t saved;
  if (sigprocmask(SIG_BLOCK, &signals, &saved)) _exit(1);
  drain();
  if (size) writeAll(tail, size);
  if (sigprocmask(SIG_SETMASK, &saved, nullptr)) _exit(1);
}

void startOutput() {
  if (!systemWrite) bindWrite();
  std::setbuf(stdout, nullptr);
  auto* stream = fwopen(nullptr, capture);
  if (!stream || std::atexit(finish)) std::abort();
  std::setbuf(stream, nullptr);
  sigfillset(&signals);
  struct sigaction action{};
  action.sa_handler = terminate;
  action.sa_mask = signals;
  action.sa_flags = SA_RESETHAND;
  constexpr int fatal[] = {SIGTERM, SIGABRT, SIGINT, SIGHUP, SIGQUIT};
  for (int signal : fatal) {
    struct sigaction prior{};
    if (sigaction(signal, nullptr, &prior)) std::abort();
    if (prior.sa_handler == SIG_IGN && signal != SIGABRT) continue;
    if (sigaction(signal, &action, nullptr)) std::abort();
  }
  original = stdout;
  stdout = stream;
}
