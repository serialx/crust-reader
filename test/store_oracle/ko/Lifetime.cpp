#include "Lifetime.h"

#include <HalStorage.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#include <cstring>

namespace {
// Only the parent compares these pages. No file, diagnostic or failed
// assertion includes the data from the child.
struct Result {
  uint32_t count, used, scratch;
  ordered::Event events[8192];
  char bytes[256 * 1024];
};
Result* output;
size_t ordinal, reject;

void finish() {
  ordered::active = card::meter = false;
  if (ordered::count > std::size(output->events)) std::_Exit(3);
  output->count = ordered::count;
  std::memcpy(output->events, ordered::events, ordered::count * sizeof(ordered::Event));
  std::_Exit(0);
}

bool run(Result& result, void (*scenario)(unsigned), unsigned id, size_t fail = SIZE_MAX) {
  const auto child = fork();
  if (!child) {
    output = &result;
    output->used = output->scratch = 0;
    reject = fail;
    // Registered before the store, so its atexit releases are included.
    if (std::atexit(finish)) std::_Exit(4);
    scenario(id);
    std::exit(0);
  }
  int status = 0;
  return child > 0 && waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0;
}

bool same(const Result& a, const Result& b) {
  return a.count == b.count && a.used == b.used && !std::memcmp(a.events, b.events, a.count * sizeof(ordered::Event)) &&
         !std::memcmp(a.bytes, b.bytes, a.used);
}

bool verify(const Result& a, Result& b, unsigned id) {
  if (!same(a, b) || !b.scratch || b.scratch >= b.used) return false;
  b.bytes[b.scratch] ^= 1;
  if (same(a, b)) return false;
  b.bytes[b.scratch] ^= 1;

  unsigned visits = 0, clears = 0;
  bool planted = false;
  for (unsigned i = 0; i < b.count; ++i) {
    auto& e = b.events[i];
    if (e.kind == ordered::Snapshot) {
      // On this parent, failed reads and parser allocation refusals return
      // false. The next explicit save succeeds even before the next load.
      if (bool(e.a) != (e.ordinal != 3 && e.ordinal != 6)) return false;
      if (e.ordinal != visits++) return false;
      const bool credentials = e.ordinal < 10 ? (id & 3) == 3 : e.ordinal != 13;
      if (e.b != credentials || e.c != (bool(id & 4) != (e.ordinal >= 10))) return false;
      if (e.ordinal == 0 && e.d != (id / 8 == 3 ? 2u : id / 8 == 2 || (id < 8 && credentials))) return false;
      e.b ^= 1;
      if (same(a, b)) return false;
      e.b ^= 1;
    }
    if (e.kind == ordered::Clear) {
      ++clears;
      if (e.a) return false;
      if (i && b.events[i - 1].kind == ordered::Delete) {
        std::swap(b.events[i - 1], e);
        if (same(a, b)) return false;
        std::swap(b.events[i - 1], e);
        planted = true;
      }
    }
  }
  return visits == 14 && clears == 6 && planted && same(a, b);
}
}  // namespace

void capture(std::string_view bytes) {
  const uint32_t n = ordered::word(bytes.size());
  if (sizeof(n) + bytes.size() > sizeof(output->bytes) - output->used) std::_Exit(2);
  std::memcpy(output->bytes + output->used, &n, sizeof(n));
  output->used += sizeof(n);
  if (n) std::memcpy(output->bytes + output->used, bytes.data(), n);
  output->used += n;
}

void captureScratch(std::string_view bytes) {
  if (!bytes.empty()) output->scratch = output->used + sizeof(uint32_t);
  capture(bytes);
}

void* operator new(size_t n) {
  if (card::meter && ordinal == reject) {
    // Match Oracle.cpp: native new refusal is terminal, with no unwinding.
    ordered::allocated(ordered::New, ordinal, n, nullptr);
    for (const auto& [path, data] : card::files) {
      capture(path);
      capture(data);
    }
    finish();
  }
  auto* p = std::malloc(n ? n : 1);
  if (!p) std::_Exit(5);
  if (card::meter) ordered::allocated(ordered::New, ordinal++, n, p);
  return p;
}
void operator delete(void* p) noexcept {
  ordered::released(ordered::Delete, p);
  std::free(p);
}
void operator delete(void* p, size_t) noexcept { ::operator delete(p); }

int main() {
  auto* p = mmap(nullptr, 2 * sizeof(Result), PROT_READ | PROT_WRITE, MAP_ANON | MAP_SHARED, -1, 0);
  if (p == MAP_FAILED) return 2;
  auto* results = static_cast<Result*>(p);
  size_t total = 0;
  for (unsigned id = 0; id < 32; ++id) {
    if (!run(results[0], runReference, id) || !run(results[1], runLive, id) || !verify(results[0], results[1], id)) {
      std::fprintf(stderr, "lifetime mismatch in case %u\n", id);
      return 1;
    }
    total += results[0].count;
  }
  // The last case includes a long account and a C-string boundary.
  // Replay every allocation in both authorization windows, one at a time.
  size_t refused = 0;
  const auto& trace = results[0];
  std::vector<uint32_t> attempts;
  bool headers = false;
  for (unsigned i = 0; i < trace.count; ++i) {
    const auto& e = trace.events[i];
    if (e.kind == ordered::Snapshot) headers = e.ordinal == 1 || e.ordinal == 12;
    if (e.kind == ordered::Clear && e.ordinal == 1) headers = false;
    if (headers && e.kind == ordered::New) attempts.push_back(e.ordinal);
  }
  if (attempts.empty()) return 3;
  for (auto attempt : attempts) {
    if (!run(results[0], runReference, 31, attempt) || !run(results[1], runLive, 31, attempt) ||
        !same(results[0], results[1]) || !results[0].count)
      return 4;
    const auto& last = results[0].events[results[0].count - 1];
    if (last.kind != ordered::New || last.ordinal != attempt || last.b != 0) return 5;
    ++refused;
  }
  munmap(p, 2 * sizeof(Result));
  std::printf("%zu scratch refusals matched.\n", refused);
  std::printf("32 boot cases, 448 reader pairs, %zu events matched. Byte, reader and release-order faults detected.\n",
              total);
}
