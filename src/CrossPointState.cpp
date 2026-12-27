#include "CrossPointState.h"

namespace {
static_assert(sizeof(SleepImageCycle) == 2 * sizeof(uint32_t) && alignof(SleepImageCycle) == alignof(uint32_t));
static_assert(offsetof(SleepImageCycle, count) == 0 && offsetof(SleepImageCycle, state) == sizeof(uint32_t));
static_assert(offsetof(CrossPointState, overlayCycle) == 8 && offsetof(CrossPointState, readerActivityLoadCount) == 16);
static_assert(offsetof(CrossPointState, lastSleepFromReader) == 17 && offsetof(CrossPointState, showBootScreen) == 18);
static_assert(offsetof(CrossPointState, openEpubPath) == (sizeof(uintptr_t) == 4 ? 20 : 24));

// Keep the mutex, path and state in the same allocation and initialize them
// at the first setup access. The Rust owner borrows the fields in place.
struct File final : PersistableStoreBase {
  CrossPointState state;
};
}  // namespace

extern "C" PersistableStoreBase* xp_state_file() {
  static File file;
  return &file;
}

extern "C" CrossPointState* xp_state_record() { return &static_cast<File*>(xp_state_file())->state; }

CrossPointState& CrossPointState::getInstance() { return *xp_state_record(); }

extern "C" CrossPointState* xp_state_save_begin(void* slot, XpStoreSink* sink, XpStorePersistOps* file) {
  auto& owner = *static_cast<File*>(xp_state_file());
  owner.beginReaderSave(CrossPointState::getFilePath(), slot, sink, file);
  return &owner.state;
}

extern "C" void xp_state_save_end(void* slot, bool ok) {
  if (!ok) LOG_ERR("PERSIST", "Failed to write %s", CrossPointState::getFilePath());
  PersistableStoreBase::endReaderSave(slot);
}
