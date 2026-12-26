// Included in the candidate only. No book path is written to a log.
#include "ReaderSave.inc"
extern "C" void oracle_reader_save(const decltype(document)*);
extern "C" void oracle_reader_error() { LOG_ERR("PERSIST", "Failed to write %s", CrossPointState::getFilePath()); }

string_view stateAction(string_view op) {
  if (op == "reader") {
    oracle_reader_save(&document);
  } else if (op == "change") {
    auto& state = APP_STATE;
    state.openEpubPath.assign(177, 'x');
    state.readerActivityLoadCount = 7;
    state.sleepCycle = {101, 102};
    state.overlayCycle = {103, 104};
    state.lastSleepFromReader = true;
    state.showBootScreen = false;
  } else if (op == "clear") {
    APP_STATE.openEpubPath.clear();
    APP_STATE.readerActivityLoadCount = 0;
  } else {
    std::exit(2);
  }
  return "void";
}

void observeState() {
  const auto& s = APP_STATE;
  fields.push_back(s.openEpubPath);
  for (uint32_t word :
       {s.sleepCycle.count, s.sleepCycle.state, s.overlayCycle.count, s.overlayCycle.state,
        uint32_t(s.readerActivityLoadCount), uint32_t(s.lastSleepFromReader), uint32_t(s.showBootScreen)})
    fields.push_back(std::to_string(word));
}
