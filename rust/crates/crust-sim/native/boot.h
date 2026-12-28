#pragma once
#include <xp_settings_table.h>

#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>

extern "C" [[noreturn]] void unserved(const char* name);
void check(bool ok, const char* name);
inline void call(const char* name) { std::printf("call %s\n", name); }
void mountCard(const char* image, bool refuse);
void loadDocuments();
void displayBegin(const char* events);
uint32_t wakeReason();
uint32_t tick();
// Offsets and widths are shared with SettingsBoard.cpp and the Rust reader.
extern uint8_t settings[704];
namespace Field {
#define FIELD(name, offset, size)        \
  inline constexpr size_t name = offset; \
  static_assert(offset + size <= sizeof(settings));
XP_SETTINGS_FIELDS(FIELD)
#undef FIELD
}  // namespace Field
extern bool board[];
extern uint8_t language;
void readCase(const char* path);
bool setupSamples();
void adoptClock();

struct CaseSamples {
  bool radioRunning, radioStopping, wifi, usb, console;
  unsigned charge, busy[3], loops, frequency, capacity;
  uint32_t allowSleepAt, loopTick, powerStart;
};
extern CaseSamples sample;
uint8_t heldButtons();
uint8_t releasedButtons();
void pollButtons();

enum class SourceTest { Replay, Refuse, Stale };
extern SourceTest sourceTest;
void checkDetached();
