#include "CrossPointState.h"

#include <StoreBridge.h>

namespace {
XpStoreState view(CrossPointState& state) {
  return {&state.openEpubPath,
          [](void* ctx) { return store_bridge::bytes(*static_cast<std::string*>(ctx)); },
          [](void* ctx, XpStoreBytes value) {
            static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(value.data), value.len);
          },
          &state.sleepCycle.count,
          &state.sleepCycle.state,
          &state.overlayCycle.count,
          &state.overlayCycle.state,
          &state.readerActivityLoadCount,
          &state.lastSleepFromReader,
          &state.showBootScreen};
}
}  // namespace
const XpStateStorage XP_STATE_STORAGE = {
    [](void* storage, XpStoreSink* sink, XpStorePersistOps* file, XpStoreState* state) {
      APP_STATE.beginReaderSave(CrossPointState::getFilePath(), storage, sink, file);
      *state = view(APP_STATE);
    },
    [](void* storage, bool ok) {
      if (!ok) LOG_ERR("PERSIST", "Failed to write %s", CrossPointState::getFilePath());
      PersistableStoreBase::endReaderSave(storage);
    }};

XpStoreState CrossPointState::readerView() { return view(*this); }
void CrossPointState::toJson(const XpStoreJsonOps& doc) const {
  auto state = view(const_cast<CrossPointState&>(*this));
  const auto& ops = doc;
  xp_store_state_save(&state, &ops);
}
bool CrossPointState::fromJson(const XpStoreJsonOps& doc) {
  auto state = view(*this);
  const auto& ops = doc;
  xp_store_state_load(&state, &ops);
  return true;
}
