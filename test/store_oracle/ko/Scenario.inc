#include <xp_ui_koreader.h>

#include "Lifetime.h"

// Boot has already bound the account. Do not run the corpus adapter's
// constructor again when a reader or the protocol visits the record.
#undef KOREADER_STORE
#define KOREADER_STORE \
  ko::View {}

namespace {
struct Sink {
  void addHeader(const std::string& key, const std::string& bytes) {
    capture(key);
    capture(bytes);
  }
};
struct Session {
  Sink* http;
  std::string temporary;
};
#include STORE_CALLS

void observe(unsigned phase, bool result) {
  ordered::emit(ordered::Snapshot, phase, result, present(), xp_reader_sleep_enabled(),
                static_cast<unsigned>(KOREADER_STORE.getServerType()));
  const auto values = options(0.5f);
  capture({reinterpret_cast<const char*>(&values), sizeof(values)});
  const char byName = filename();
  capture({&byName, 1});
  capture(KOREADER_STORE.getUsername());
  capture(KOREADER_STORE.getPassword());
  capture(KOREADER_STORE.getServerUrl());
  for (const auto& h : KOREADER_STORE.getCustomHeaders()) {
    capture(h.name);
    capture(h.value);
  }
  for (const auto& [name, bytes] : card::files) {
    capture(name);
    capture(bytes);
  }
  for (const auto& op : card::trace) capture(op);
  for (const auto& line : store_test::logs) capture(line);
}

void exerciseHeaders() {
  Sink sink;
  Session session{&sink, {}};
  for (bool basic : {false, true}) {
    const auto span = xp_ko_secret(&session, basic);
    captureScratch(session.temporary);
    const uint8_t name = 'K';
    xp_ko_header(&session, {&name, 1}, span);
    ordered::emit(ordered::Clear, basic, session.temporary.size(), session.temporary.capacity());
  }
}
}  // namespace

void RUN_SCENARIO(unsigned id) {
  const unsigned mode = id / 8;
  const std::string user(38, char('a' + id % 20));
  std::string pass(49, char('A' + id % 20));
  std::string input = "{\"username\":\"" + ((id & 1) ? user : "") + "\",\"password\":\"" + ((id & 2) ? pass : "") +
                      "\",\"syncOnSleep\":" + ((id & 4) ? "true" : "false");
  if (mode != 0) input += mode == 1 ? ",\"cfgVersion\":2" : ",\"cfgVersion\":3";
  if (mode == 2) input += ",\"serverUrl\":\"fixture.invalid///\"";
  if (mode == 3) input += ",\"serverType\":2,\"syncBehavior\":1";
  card::files[LiveSync::getFilePath()] = input + "}";
  cssTestFailAllocation(SIZE_MAX);
  ordered::active = card::meter = true;
  boot();
  observe(0, true);
  observe(1, LiveSync::loadFromFile());
  exerciseHeaders();
  observe(2, LiveSync::saveToFile());

  card::fault = "read";
  observe(3, LiveSync::loadFromFile());
  card::fault.clear();
  observe(4, LiveSync::saveToFile());
  observe(5, LiveSync::loadFromFile());
  cssTestFailAllocation(0);
  observe(6, LiveSync::loadFromFile());
  cssTestFailAllocation(SIZE_MAX);
  observe(7, LiveSync::saveToFile());
  observe(8, LiveSync::loadFromFile());

  // Keep a second header alive when only the first header is replaced.
  ko::xp_ko_store_assign(XP_SYNC_STORE_HEADER1_NAME, 0, syncSpan(user));
  ko::xp_ko_store_assign(XP_SYNC_STORE_HEADER1_VALUE, 0, syncSpan(pass));
  {
    card::Pause pause;
    card::files[LiveSync::getFilePath()] = input + ",\"headers\":[{}]}";
  }
  observe(9, LiveSync::loadFromFile());
  if (mode == 3) pass[21] = 0;
  ko::xp_ko_store_assign(XP_SYNC_STORE_SYNC_ON_SLEEP, !(id & 4), {});
  ko::xp_ko_store_assign(XP_SYNC_STORE_USERNAME, 0, syncSpan(user));
  ko::xp_ko_store_assign(XP_SYNC_STORE_PASSWORD, 0, syncSpan(pass));
  observe(10, true);
  observe(11, LiveSync::saveToFile());
  observe(12, LiveSync::loadFromFile());
  exerciseHeaders();
  LiveSync::clearCredentials();
  observe(13, true);
}
