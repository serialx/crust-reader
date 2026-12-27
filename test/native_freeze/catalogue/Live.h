#pragma once

// Share the native file, semaphore, output stream and allocation counter with the reference.
static const char* terminal;
extern "C" {
void exercise(int status, int expected, int groups, int reserve);
void lock_catalogue(void*) { xSemaphoreTakeRecursive(1, portMAX_DELAY); }
void unlock_catalogue(void*) { xSemaphoreGiveRecursive(1); }
bool fault(const char* name) { return planted(name); }
void emit(const char* text, size_t n) { fwrite(text, 1, n, stdout); }
void octets(const uint8_t* text, size_t n) { bytes(text, n); }
void completed(const char* result) { printf("result %s %d\n", result, reads); }

void* acquire(size_t size, const char* bank, size_t width, bool checked) {
  printf("site %d %s %zu %d\n", attempts::number + 1, bank, width, checked);
  try {
    return attempts::allocate(size);
  } catch (const std::bad_alloc&) {
    if (checked) {
      puts("factory refused");
    } else {
      terminal = bank;
      printf("refused %d\n", attempts::number);
      if (planted("absorbed")) {
        // A broken adapter silently supplies a block on the failed request.
        auto* p = malloc(size);
        assert(p);
        attempts::live[attempts::number] = p;
        return p;
      }
    }
    return nullptr;
  }
}
void relinquish(void* p) { attempts::release(p); }
[[noreturn]] void exhausted() {
  assert(terminal && attempts::number == attempts::refused);
  printf("abort %d %s PANIC (exception/abort) abort() was called at PC 0x... on core 0\n", attempts::number, terminal);
  fflush(stdout);
  std::_Exit(86);
}
}
