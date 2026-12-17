#pragma once

#include <HalStorage.h>
#include <xp_ffi.h>

#include <cstddef>
#include <string>
#include <vector>

// One StarDict dictionary found under /dictionaries or /.dictionaries: a
// subfolder holding <stem>.idx plus <stem>.dict or <stem>.dict.dz.
struct DictionaryEntry {
  std::string name;  // subfolder name (shown to the user, stored in settings)
  std::string stem;  // index basename without .idx
};

namespace DictionaryRegistry {

// Buffer size, in bytes with the terminator, for a dictionary folder name or
// index stem read from the SD card. SETTINGS.dictionaryName is the same size,
// so every folder the registry lists can be stored as the selected dictionary.
inline constexpr size_t MAX_NAME_BYTES = 128;

struct Context {
  static_assert(XP_DICTIONARY_REGISTRY_SLOT_ROOT == 0 && XP_DICTIONARY_REGISTRY_SLOT_FOLDER == 1);
  HalFile directories[XP_DICTIONARY_REGISTRY_SLOT_FOLDER + 1];
  HalFile entries[XP_DICTIONARY_REGISTRY_SLOT_FOLDER + 1];
  std::vector<DictionaryEntry>* output = nullptr;
  std::string* resolved = nullptr;
};

XpDictionaryRegistry services(Context& context);

// Scan /dictionaries/*/ and /.dictionaries/*/ for dictionaries. Folders with
// multiple index stems are ambiguous and skipped. Result is sorted
// case-insensitively by name.
void discover(std::vector<DictionaryEntry>& out);

// Resolve a folder name to its extensionless base path
// ("/dictionaries/<folder>/<stem>" or "/.dictionaries/<folder>/<stem>").
// Returns false if the folder holds no usable dictionary in either root.
bool resolveBasePath(const char* folderName, std::string& basePathOut);

}  // namespace DictionaryRegistry
