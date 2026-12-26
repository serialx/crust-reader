// The recents fixtures intentionally omit ObfuscationUtils.cpp. Its only
// shared operation here is the same String append used by StoreJson.
#include <StoreJson.h>

extern "C" bool xp_store_append(void* p, const uint8_t* data, size_t n) { return store_bridge::append(p, data, n); }
