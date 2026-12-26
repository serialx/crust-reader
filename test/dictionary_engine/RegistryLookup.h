#pragma once

#include <DictionaryRegistry.h>

#ifdef XP_TEST_REGISTRY_DISCOVERY
#include "RegistryDiscovery.h"
#endif

// Historical source roots still provide this wrapper for native selection.
#ifdef XP_TEST_REGISTRY_LOOKUP
#include <cstring>

namespace DictionaryRegistry {
inline bool resolveBasePath(const char* folderName, std::string& basePathOut) {
  Context context;
  context.resolved = &basePathOut;
  const auto io = services(context);
  return xp_dictionary_registry(&io, reinterpret_cast<const uint8_t*>(folderName), folderName ? strlen(folderName) : 0,
                                false);
}
}  // namespace DictionaryRegistry
#endif
