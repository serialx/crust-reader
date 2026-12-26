#include "Trace.h"

#include <xp_settings.h>

// Keep identities across commands in one scenario. Neither addresses nor allocated data leave the fork.
namespace ordered {
namespace {
struct Block {
  const void* p;
  size_t id, size;
};
Block live[4096];
size_t serial, highWater;
Block* find(const void* p) {
  for (size_t i = 0; i < highWater; ++i) {
    auto& block = live[i];
    if (block.p == p) return &block;
  }
  if (!p) {
    if (highWater == sizeof(live) / sizeof(*live)) std::abort();
    return &live[highWater++];
  }
  return nullptr;
}
}  // namespace
void allocated(Kind kind, size_t ordinal, size_t n, const void* p, size_t alignment) {
  if (!active) return;
  const size_t id = p ? ++serial : 0;
  emit(kind, ordinal, n, id, alignment);
  if (p) *find(nullptr) = {p, id, n};
}
void released(Kind kind, const void* p) {
  if (!active || !p) return;
  // Ignore unmetered host filesystem and observer allocations.
  if (auto block = find(p)) {
    emit(kind, block->id, block->size);
    *block = {};
  }
}
}  // namespace ordered

extern "C" {
using namespace ordered;
size_t cssTestAllocationAttempts();
void* original_malloc(size_t, uint32_t);
void* original_aligned_alloc(size_t, size_t, uint32_t);
void* original_realloc(void*, size_t, uint32_t);
void original_free(void*);

void* heap_caps_malloc(size_t n, uint32_t caps) {
  auto p = original_malloc(n, caps);
  allocated(Malloc, cssTestAllocationAttempts() - 1, n, p);
  return p;
}
void* heap_caps_aligned_alloc(size_t alignment, size_t n, uint32_t caps) {
  auto p = original_aligned_alloc(alignment, n, caps);
  allocated(Aligned, cssTestAllocationAttempts() - 1, n, p, alignment);
  return p;
}
void* heap_caps_realloc(void* p, size_t n, uint32_t caps) {
  auto block = active && p ? find(p) : nullptr;
  auto next = original_realloc(p, n, caps);
  if (active) {
    const size_t id = block ? block->id : next ? ++serial : 0;
    emit(Realloc, cssTestAllocationAttempts() - 1, n, id, block ? block->size : 0, next != nullptr);
    if (next) *(block ? block : find(nullptr)) = {next, id, n};
  }
  return next;
}
void heap_caps_free(void* p) {
  released(Free, p);
  original_free(p);
}
void ordered_state_finish() {
  if (stateCase) emit(Finish, 0);
}
void ordered_scratch(uint32_t phase, size_t n) { leaf(Scratch, phase, n); }
void ordered_field(uint32_t op, const XpStoreJsonPath* path) {
  if (!active) return;
  auto key = [](const char* name) { return name ? tag(name) : 0u; };
  emit(Field, op, path->index, path->subindex, key(path->key), key(path->field));
  if (path->subfield) emit(Field, 3, key(path->subfield));
}
void ordered_vector(size_t step, size_t n, size_t len, size_t capacity, size_t width) {
  emit(step ? Capacity : VectorReserve, step, n, len, capacity, width);
}
}

// The ABI width of a row is the number of adjacent native strings.
extern "C" void ordered_rows(uint32_t event, size_t a, size_t b, size_t c, size_t d) {
  using namespace ordered;
  switch (event) {
    case VectorReserve:
      emit(VectorReserve, 0, a, b, c, d * sizeof(std::string));
      break;
    case Capacity:
      emit(Capacity, 0, a, b);
      break;
    case Push:
      emit(Push, 0, a, b);
      break;
    case Row:
      emit(Row, a, b);
      break;
    default:
      std::abort();
  }
}

// Both the corpus and KO lifetime executables link the same instrumented Rust archive.
extern "C" bool oracle_row_case() { return ordered::rowCase; }
extern "C" void oracle_copy(size_t index, size_t field) {
  if (ordered::rowCase) ordered::emit(ordered::Copy, index, field);
}
