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
void reloadTheme();
void displayBegin(const char* events);
unsigned panelRefreshes();
uint32_t wakeReason();
uint32_t tick();
// Offsets and widths are shared with SettingsBoard.cpp and the Rust reader.
constexpr size_t settingsBytes = 704;
extern uint8_t* settings;
namespace Field {
#define FIELD(name, offset, size)        \
  inline constexpr size_t name = offset; \
  static_assert(offset + size <= settingsBytes);
XP_SETTINGS_FIELDS(FIELD)
#undef FIELD
}  // namespace Field
extern bool board[];
void selectLanguage();
void readCase(const char* path);
bool setupSamples();
void adoptClock();
extern bool sleeping;

struct CaseSamples {
  bool injectGrid;
  bool radioRunning, radioStopping, wifi, usb, console;
  unsigned charge, loops, frequency, capacity;
  std::vector<uint8_t> busy;
  // A synchronous callback can advance the sampled clock inside a turn.
  uint32_t elapsedMs;
  struct ClockCall {
    uintptr_t begin, end;
    uint32_t ms;
  };
  std::vector<ClockCall> clock;
  size_t consumed;
  bool captured;
  uint32_t allowSleepAt, loopTick, powerStart;
};
extern CaseSamples sample;
constexpr uint8_t powerMask = 1u << 6;
uint8_t heldButtons();
uint8_t pressedButtons();
uint32_t buttonDuration();
uint8_t contactsAt(uint32_t);
extern uint32_t endTick;
uint8_t releasedButtons();
void pollButtons();
uint32_t nextContactTick();

enum class SourceTest { Replay, Refuse, Stale };
extern SourceTest sourceTest;
void checkDetached();
