#pragma once
#include <OpdsEntry.h>

// Model the same affordable row count on hosts with a different sizeof(std::string).
struct HostHeap {
  size_t rows = 64;
  size_t getMaxAllocHeap() const { return 4096 + rows * sizeof(OpdsEntry); }
};
inline HostHeap ESP;
