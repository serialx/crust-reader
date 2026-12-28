#pragma once
#include <cstddef>
#include <functional>
namespace freeink {
class MemoryManager {
 public:
  struct Sink {
    const char* name;
    int priority;
    std::function<size_t(size_t)> release;
  };
  static MemoryManager& instance();
  void registerSink(Sink);
  size_t freeBytes() const;
  bool ensureFree(size_t);
};
}  // namespace freeink
