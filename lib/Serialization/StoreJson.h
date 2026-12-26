#pragma once

#include <Arduino.h>
#include <xp_settings.h>

#include <string_view>

namespace store_bridge {
struct Input {
  XpStoreInputStorage storage{};
  XpStoreJsonOps ops{};
  Input() = default;
  Input(const Input&) = delete;
  ~Input() {
    if (ops.ctx) xp_store_input_close(&storage);
  }
};

inline bool append(void* ctx, const uint8_t* data, size_t size) {
  return static_cast<String*>(ctx)->concat(reinterpret_cast<const char*>(data), size) != 0;
}
struct Output {
  XpStoreOutputStorage storage;
  XpStoreJsonOps ops{};
  String bytes;
  Output() { xp_store_output(&storage, &bytes, append, &ops); }
  Output(const Output&) = delete;
};
inline XpStoreJsonPath rootKey(const char* key) { return {key, SIZE_MAX, nullptr, SIZE_MAX, nullptr, false}; }
inline XpStoreJsonPath rowField(const char* key, size_t i, const char* field) {
  return {key, i, field, SIZE_MAX, nullptr, false};
}
inline const char* text(const XpStoreJsonOps& json, const XpStoreJsonPath& path) {
  return reinterpret_cast<const char*>(json.text(json.ctx, &path).data);
}
inline XpStoreBytes encodedBytes(size_t plainSize, const String& value) {
  if (plainSize && !value.length()) return {nullptr, SIZE_MAX};
  return {reinterpret_cast<const uint8_t*>(value.c_str()), value.length()};
}
inline void putEncoded(const XpStoreJsonOps& json, const XpStoreJsonPath& path, size_t plainSize, const String& value) {
  json.put(json.ctx, &path, XP_JSONWRITE_STRING, 0, encodedBytes(plainSize, value));
}
inline void put(const XpStoreJsonOps& json, const XpStoreJsonPath& path, std::string_view s) {
  json.put(json.ctx, &path, XP_JSONWRITE_STRING, 0, {reinterpret_cast<const uint8_t*>(s.data()), s.size()});
}
}  // namespace store_bridge
