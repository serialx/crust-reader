// Single-threaded recursive resource lock for the shipping update canvas.
#include <Arduino.h>

#include "boot.h"

struct StaticSemaphore_t {
  unsigned depth = 0;
};
constexpr unsigned portMAX_DELAY = UINT32_MAX;
static SemaphoreHandle_t xSemaphoreCreateRecursiveMutexStatic(StaticSemaphore_t* lock) { return lock; }
static void xSemaphoreTakeRecursive(SemaphoreHandle_t handle, unsigned) {
  ++static_cast<StaticSemaphore_t*>(handle)->depth;
}
static void xSemaphoreGiveRecursive(SemaphoreHandle_t handle) {
  auto& depth = static_cast<StaticSemaphore_t*>(handle)->depth;
  check(depth != 0, "update unlock");
  --depth;
}
static void vSemaphoreDelete(SemaphoreHandle_t handle) {
  check(!static_cast<StaticSemaphore_t*>(handle)->depth, "busy update lock");
}
#include "activities/settings/UpdateCanvas.cpp"

// The Rust validator owns admission. Expose only the mounted file and
// partition size. Any operation beyond the size refusal stops the run.
namespace {
struct Validation {
  const char* path;
  HalFile file;
};
static_assert(sizeof(Validation) <= 24 * sizeof(uint64_t) && alignof(Validation) <= alignof(uint64_t));

size_t operation(void* ctx, uint32_t op, size_t, size_t, uint8_t*) {
  auto& input = *static_cast<Validation*>(ctx);
  switch (op) {
    case XP_FLASH_OPEN:
      return Storage.openFileForRead("FLASH", input.path, input.file) && input.file;
    case XP_FLASH_SIZE:
      return input.file.fileSize();
    case XP_FLASH_CLOSE:
      check(input.file.close(), "validation close");
      return 0;
    case XP_FLASH_FREE:
      return 0;  // No scratch allocated on this path.
    default:
      unserved("flash operation");
  }
}
void diagnostic(void*, uint32_t event, size_t size, size_t, size_t, size_t, const uint8_t*) {
  if (event != 1) unserved("flash diagnostic");
  std::printf("validate: too small: %zu\n", size);
}
}  // namespace

size_t HalFile::fileSize() { return fileSize64(); }
extern "C" {
bool xp_update_probe(void* storage, const char* path, uint32_t* size) {
  static_assert(sizeof(HalFile) <= 32 && alignof(HalFile) <= 8);
  auto& file = *new (storage) HalFile;
  if (!Storage.openFileForRead("FW", path, file) || !file) return false;
  *size = file.fileSize();
  file.close();
  return true;
}
void xp_update_end_probe(void* storage) { std::destroy_at(static_cast<HalFile*>(storage)); }
uint32_t xp_update_partition() { return 0x640000; }  // partitions.csv, both OTA slots
void xp_update_validation(void* storage, XpImageValidation* job, const char* path, uint32_t limit) {
  auto* input = new (storage) Validation{path, {}};
  *job = {{input, operation, diagnostic, nullptr, 0}, limit};
}
void xp_update_end_flash(void* storage) { std::destroy_at(static_cast<Validation*>(storage)); }
}
