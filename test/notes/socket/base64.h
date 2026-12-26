#pragma once
#include <cstdlib>
#include <string>
namespace base64 {
// These fixtures have no userinfo in the URL. Authorization comes from the store.
inline std::string encode(const char*) { std::abort(); }
}  // namespace base64
