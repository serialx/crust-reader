#pragma once

#include <xp_json.h>

#include <cstdint>
#include <limits>
#include <string>
#include <string_view>

namespace pluginhttp {
struct Value {
  XpJsonView view{};
  bool parse(std::string_view source) {
    return xp_json_slice_document(reinterpret_cast<const uint8_t*>(source.data()), source.size(), &view);
  }
  Value operator[](std::string_view key) const {
    return {xp_json_slice_member(view, reinterpret_cast<const uint8_t*>(key.data()), key.size())};
  }
  size_t size() const { return xp_json_slice_count(view); }
  bool pair(size_t& cursor, Value& key, Value& value) const {
    return xp_json_slice_pair(view, &cursor, &key.view, &value.view);
  }
  uint32_t kind() const { return view.kind & 0x7fffffff; }
  bool isNull() const { return kind() == XP_JSON_MISSING || kind() == XP_JSON_NULL; }
  std::string text(std::string_view fallback = {}) const {
    if (kind() != XP_JSON_STRING) return std::string(fallback);
    std::string out;
    xp_json_slice_text(view, &out, [](void* p, const uint8_t* data, size_t size) {
      static_cast<std::string*>(p)->append(reinterpret_cast<const char*>(data), size);
    });
    return out;
  }
  std::string_view stringView(std::string& scratch) const {
    if (kind() == XP_JSON_STRING && view.len >= 2) {
      std::string_view raw(reinterpret_cast<const char*>(view.data + 1), view.len - 2);
      if (raw.find('\\') == raw.npos) return raw;
      scratch = text();
    } else {
      int64_t n;
      scratch = xp_json_slice_integer(view, &n) ? std::to_string(n) : std::string{};
    }
    return scratch;
  }
  template <typename T>
  T integer(T fallback) const {
    int64_t n;
    return xp_json_slice_integer(view, &n) && n >= std::numeric_limits<T>::min() && n <= std::numeric_limits<T>::max()
               ? static_cast<T>(n)
               : fallback;
  }
  bool next(size_t& cursor, Value& element) const { return xp_json_slice_next(view, &cursor, &element.view); }
};
}  // namespace pluginhttp
