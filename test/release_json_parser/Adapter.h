#pragma once

#include <cstdlib>
#include <fstream>
#include <string>

#include "../../rust/crates/xp-ffi/include/xp_ota.h"

#define ReleaseJsonParser LegacyRelease
#include "legacy/ReleaseJsonParser.cpp"
#undef ReleaseJsonParser
static_assert(sizeof(XpReleaseScratch) <= sizeof(LegacyRelease));

// Record complete sessions separately so two parsers can be live in one test.
// The Rust replay checks the public result at every feed, including partial input.
class ReleaseJsonParser : public LegacyRelease {
  std::string trace;
  std::string name = "firmware.bin";
  bool fresh = true;
  void number(size_t n) { trace.append(reinterpret_cast<const char*>(&n), sizeof(n)); }
  void field(const char* s) {
    number(strlen(s));
    trace += s;
  }

 public:
  ~ReleaseJsonParser() {
    if (const auto* path = std::getenv("RELEASE_TRACE")) {
      std::ofstream file(path, std::ios::binary | std::ios::app);
      if (!(file << trace)) std::abort();
    }
  }
  void reset() {
    LegacyRelease::reset();
    fresh = true;
  }
  void setFirmwareAssetName(const char* target) {
    LegacyRelease::setFirmwareAssetName(target);
    name = target;
  }
  void feed(const char* data, size_t n) {
    LegacyRelease::feed(data, n);
    if (!std::getenv("RELEASE_TRACE")) return;
    trace += char(fresh);
    fresh = false;
    field(name.c_str());
    number(n);
    trace.append(data, n);
    trace += char(foundTag());
    trace += char(foundFirmware());
    field(getTagName());
    field(getFirmwareUrl());
    number(getFirmwareSize());
  }
};
