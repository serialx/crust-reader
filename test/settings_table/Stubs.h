#pragma once
// The hardware and store facts the settings table reads, as plain values.
#include <xp_ffi.h>
#include <xp_font_registry.h>

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace table_test {
struct Probes {
  bool light, warm, toggle, tilt, clock, cover;
};
inline Probes probes{};
}  // namespace table_test

struct HalFrontlight {
  bool present() const { return table_test::probes.light; }
  bool hasColorTemperature() const { return table_test::probes.warm; }
};
inline HalFrontlight Frontlight;
struct HalClock {
  void setTimezone(const char*) {}
  bool isAvailable() const { return table_test::probes.clock; }
};
inline HalClock halClock;
struct HalTiltSensor {
  bool isAvailable() const { return table_test::probes.tilt; }
};
inline HalTiltSensor halTiltSensor;
struct HalGPIO {
  bool hasToggleSwitch() const { return table_test::probes.toggle; }
};
inline HalGPIO gpio;
struct UITheme {
  static bool supportsCoverGrid() { return table_test::probes.cover; }
};

struct SdCardFontFamilyInfo {
  std::string name;
};
struct SdFontCatalog {
  std::vector<SdCardFontFamilyInfo> getFamilies() const { return {}; }
  size_t getFamilyCount() const { return 0; }
  const XpLoadedFonts* raw() const { return nullptr; }
};

enum class KOReaderServerType : uint8_t {};
enum class DocumentMatchMethod : uint8_t {};
enum class KOReaderSyncBehavior : uint8_t {};
// The web page reads and writes the sync rows in Rust. The table needs only the types.
struct KOReaderCredentialStore {
  struct Header {
    std::string name, value;
  };
  std::string getUsername() const { return {}; }
  std::string getPassword() const { return {}; }
  std::string getServerUrl() const { return {}; }
  std::vector<Header> getCustomHeaders() const { return std::vector<Header>(2); }
  KOReaderServerType getServerType() const { return {}; }
  DocumentMatchMethod getMatchMethod() const { return {}; }
  KOReaderSyncBehavior getSyncBehavior() const { return {}; }
  bool getSendMetadata() const { return false; }
  bool getSyncClippings() const { return false; }
  bool getSyncOnSleep() const { return false; }
  void setCredentials(const std::string&, const std::string&) {}
  void setServerUrl(const std::string&) {}
  void setCustomHeader(size_t, const std::string&, const std::string&) {}
  void setServerType(KOReaderServerType) {}
  void setMatchMethod(DocumentMatchMethod) {}
  void setSyncBehavior(KOReaderSyncBehavior) {}
  void setSendMetadata(bool) {}
  void setSyncClippings(bool) {}
  void setSyncOnSleep(bool) {}
  bool saveToFile() { return true; }
};
inline KOReaderCredentialStore KOREADER_STORE;

struct DictionaryEntry {
  std::string name, stem;
};
namespace DictionaryRegistry {
inline constexpr size_t MAX_NAME_BYTES = 128;
struct Context {
  std::vector<DictionaryEntry>* output;
};
inline XpDictionaryRegistry services(Context&) { return {}; }
inline void sortByName(std::vector<DictionaryEntry>&) {}
}  // namespace DictionaryRegistry

#include <I18nKeys.h>
struct I18n {
  static const char* get(StrId) { return ""; }
};
inline I18n I18N;
