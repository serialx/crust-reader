#pragma once
#include <HalStorage.h>
#include <xp_ffi.h>
struct Page {
  enum class Ownership { Borrowed } ownership{};
  XpPageInfo info{};
  uint32_t visibleTextOffset = 0;
  size_t arenaSize = 0;
  uint8_t* arena = nullptr;
  static inline unsigned releases;
  ~Page() {
    printf("release page %u\n", visibleTextOffset);
    dump("arena", {reinterpret_cast<char*>(arena), arenaSize});
    ++releases;
  }
  static void operator delete(void* p) { ::operator delete(p); }
};
