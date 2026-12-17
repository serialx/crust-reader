#pragma once
#include <xp_recent_store.h>

#include <optional>
#include <string_view>

struct RecentBook {
  std::string_view path, title, author, coverBmpPath;
};

namespace recent_books {
inline constexpr int MAX_RECENT_BOOKS = 10;
inline constexpr char PATH[] = "/.crosspoint/recent.json";
inline XpStoreBytes bytes(std::string_view s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
inline void addBook(std::string_view path, std::string_view title, std::string_view author, std::string_view cover) {
  xp_recent_add(bytes(path), bytes(title), bytes(author), bytes(cover));
}
inline bool removeByPath(std::string_view path) { return xp_recent_remove(bytes(path)); }
inline size_t count() { return xp_recent_at(0, nullptr); }
// Library mutations take RenderLock. Do not retain these views across a mutation.
inline std::optional<RecentBook> at(size_t index) {
  XpStoreBytes fields[4];
  if (index >= xp_recent_at(index, fields)) return std::nullopt;
  auto view = [](XpStoreBytes s) { return std::string_view(reinterpret_cast<const char*>(s.data), s.len); };
  return RecentBook{view(fields[0]), view(fields[1]), view(fields[2]), view(fields[3])};
}
}  // namespace recent_books
