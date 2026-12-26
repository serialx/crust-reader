// Storage for one immutable Rust-owned string. Keep the C++ library's
// constructor and assignment allocation policies on each platform.
static_assert(sizeof(std::string) <= 6 * sizeof(uintptr_t) && alignof(std::string) <= alignof(uintptr_t));
extern "C" void xp_exchange_text_init(void* slot, XpSyncSpan value, bool assign, size_t inner, bool outer) {
  const auto* bytes = value.len ? reinterpret_cast<const char*>(value.data) : "";
  auto& text = assign ? *new (slot) std::string : *new (slot) std::string(bytes, value.len);
  if (assign) text.assign(bytes, value.len);
  if (inner) text.erase(inner, 3);
  if (outer) text.erase(5, 3);
}
extern "C" XpSyncSpan xp_exchange_text_view(const void* slot) {
  const auto& text = *static_cast<const std::string*>(slot);
  return {reinterpret_cast<const uint8_t*>(text.data()), text.size()};
}
extern "C" void xp_exchange_text_drop(void* slot) { std::destroy_at(static_cast<std::string*>(slot)); }
