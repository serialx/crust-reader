#pragma once
#include <ObfuscationUtils.h>
#include <StoreJson.h>
#include <xp_settings.h>

#include <algorithm>
#include <cstring>
#include <memory>
#include <string_view>
#include <vector>

namespace store_bridge {
inline XpStoreBytes bytes(std::string_view value) {
  return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
}

struct RowStrings {
  std::string& (*lookup)(RowStrings*, size_t, uint32_t);
  String* encoded = nullptr;
  std::string& at(size_t row, uint32_t id) { return lookup(this, row, id); }

  XpStoreRows strings() {
    return {this,
            nullptr,
            nullptr,
            [](void* ctx, size_t row, uint32_t id) { return bytes(static_cast<RowStrings*>(ctx)->at(row, id)); },
            [](void* ctx, size_t row, uint32_t id, XpStoreBytes value, size_t capacity) {
              auto& text = static_cast<RowStrings*>(ctx)->at(row, id);
              text.assign(value.len ? reinterpret_cast<const char*>(value.data) : "", value.len);
              if (capacity != value.len) text.resize(capacity);
              return reinterpret_cast<uint8_t*>(text.data());
            },
            [](void* ctx, uint32_t id, XpStoreBytes value, size_t limit) -> uint32_t {
              bool ok = false, tooLong = false;
              static_cast<RowStrings*>(ctx)->at(SIZE_MAX, id) =
                  obfuscation::deobfuscateFromBase64(reinterpret_cast<const char*>(value.data), limit, &ok, &tooLong);
              return static_cast<uint32_t>(ok) | (static_cast<uint32_t>(tooLong) << 1);
            },
            [](void* ctx, size_t row, uint32_t id) -> XpStoreBytes {
              auto& owner = *static_cast<RowStrings*>(ctx);
              *owner.encoded = obfuscation::obfuscateToBase64(owner.at(row, id));
              return encodedBytes(owner.at(row, id).size(), *owner.encoded);
            },
            nullptr};
  }
};

// C++ containers remain owned by the public facade. Rust borrows their primitive operations.
template <typename T, XpStoreStoreKind Kind>
struct Rows : RowStrings {
  std::vector<T>& values;
  T* scratch;
  std::string& (*field)(T&, uint32_t);
  std::string* extra = nullptr;

  Rows(std::vector<T>& entries, T* pending, std::string& (*getField)(T&, uint32_t), std::string* extraText = nullptr)
      : RowStrings{lookupString}, values(entries), scratch(pending), field(getField), extra(extraText) {}

  static std::string& lookupString(RowStrings* ctx, size_t row, uint32_t id) {
    auto& self = *static_cast<Rows*>(ctx);
    if (id == 8) return *self.extra;
    return self.field(row == SIZE_MAX ? *self.scratch : self.values[row], id);
  }

  XpStoreRows ops(void (*diagnostic)(void*, uint32_t, size_t, size_t, size_t)) {
    return {static_cast<RowStrings*>(this),
            [](void* ctx) { return static_cast<Rows*>(static_cast<RowStrings*>(ctx))->values.size(); },
            [](void* ctx, uint32_t op, size_t index) {
              auto& self = *static_cast<Rows*>(static_cast<RowStrings*>(ctx));
              switch (op) {
                case XP_ROWEDIT_CLEAR:
                  self.values.clear();
                  break;
                case XP_ROWEDIT_RESERVE:
                  self.values.reserve(index);
                  break;
                case XP_ROWEDIT_RESETSCRATCH:
                  std::destroy_at(self.scratch);
                  std::construct_at(self.scratch);
                  break;
                case XP_ROWEDIT_APPENDSCRATCH:
                  if constexpr (Kind == XP_STOREKIND_OPDS || Kind == XP_STOREKIND_TOKENS)
                    self.values.push_back(std::move(*self.scratch));
                  else
                    self.values.push_back(*self.scratch);
                  break;
                case XP_ROWEDIT_ERASE:
                  if constexpr (Kind != XP_STOREKIND_OPDS)
                    self.values.erase(self.values.begin() + static_cast<ptrdiff_t>(index));
                  break;
                case XP_ROWEDIT_MOVETOFRONT:
                  if constexpr (Kind == XP_STOREKIND_RECENT)
                    std::rotate(self.values.begin(), self.values.begin() + index, self.values.begin() + index + 1);
                  break;
                case XP_ROWEDIT_INSERTFRONT:
                  if constexpr (Kind == XP_STOREKIND_RECENT)
                    self.values.insert(self.values.begin(), std::move(*self.scratch));
                  break;
                case XP_ROWEDIT_RESIZE:
                  if constexpr (Kind == XP_STOREKIND_RECENT) self.values.resize(index);
                  break;
                case XP_ROWEDIT_APPENDMOVE:
                  if constexpr (Kind == XP_STOREKIND_TOKENS) self.values.push_back(std::move(*self.scratch));
                  break;
              }
            },
            RowStrings::strings().get,
            RowStrings::strings().set,
            RowStrings::strings().decode,
            RowStrings::strings().encoded,
            diagnostic};
  }
};
template <typename T, XpStoreStoreKind Kind>
bool load(uint32_t kind, const XpStoreJsonOps& jsonOps, Rows<T, Kind>& rows,
          void (*diagnostic)(void*, uint32_t, size_t, size_t, size_t)) {
  const auto rowOps = rows.ops(diagnostic);
  return xp_store_rows_load(kind, &jsonOps, &rowOps);
}
template <typename T, XpStoreStoreKind Kind>
void save(uint32_t kind, const XpStoreJsonOps& jsonOps, Rows<T, Kind>& rows) {
  String encoded;
  rows.encoded = &encoded;
  const auto rowOps = rows.ops(nullptr);
  xp_store_rows_save(kind, &jsonOps, &rowOps);
  rows.encoded = nullptr;
}
}  // namespace store_bridge
