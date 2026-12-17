#pragma once
#include "Arduino.h"
namespace HalMemory {
struct Heap {
  size_t freeBytes, largestBlockBytes;
};
inline Heap getDefaultHeap() { return {ESP.getFreeHeap(), ESP.getMaxAllocHeap()}; }
}  // namespace HalMemory
