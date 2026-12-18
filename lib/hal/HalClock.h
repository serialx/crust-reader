#pragma once

#include <Arduino.h>
#include <Rtc.h>
#include <xp_hal.h>

class HalClock;
extern HalClock halClock;  // Singleton

class HalClock {
  mutable Rtc _sdkRtc;
  mutable XpHalClock state{};
  mutable uint32_t lastReadMs = 0;
  bool cachedUtc(time_t& out, bool cachedOnly) const;

 public:
  // Call after BoardConfig has selected the active device.
  void begin();

  // Lend the same polling state and RTC callbacks to a synchronous Rust read.
  XpHalClock* readContext(XpHalClockServices& services) const;

  uint32_t readAgeMs() const { return millis() - lastReadMs; }

  // True if an RTC is present on this device
  bool isAvailable() const { return state.available; }

  // Set the POSIX TZ rule (e.g. "CET-1CEST,M3.5.0,M10.5.0/3") applied to every
  // read. nullptr/empty falls back to UTC. Drops the read cache so the change
  // shows immediately.
  void setTimezone(const char* posixTz);

  bool utcNow(time_t& out) const;

  // Current wall-clock time in the configured timezone.
  // Returns false if RTC is not available.
  bool localTime(struct tm& out, bool cachedOnly = false) const;

  // Format the local time into a caller-provided buffer.
  // 24h mode produces "HH:MM" (needs >=6 bytes); 12h mode produces "H:MM AM"/"HH:MM PM" (needs >=9 bytes).
  // Returns false if RTC is not available.
  bool formatTime(char* buf, size_t bufSize, bool use12Hour = false, bool cachedOnly = false) const;

  // Sync the RTC from an NTP server. Requires WiFi to be connected.
  // Blocks for up to ~5s while waiting for SNTP response.
  // Returns true if the RTC was successfully updated.
  //
  // Debouncing (skip if already synced once) is enforced by the caller, not here,
  // so the HAL stays free of any app-layer settings dependency.
  bool syncFromNTP();
};
