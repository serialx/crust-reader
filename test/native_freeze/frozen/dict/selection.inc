namespace {
struct Directory {
  DictionaryRegistry::Context context;
  std::string path;
};
static_assert(sizeof(Directory) <= 64 * sizeof(uintptr_t) && alignof(Directory) <= alignof(uintptr_t));
}  // namespace
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
extern "C" void xp_selection_forget(const void* storage) { renderer.forgetDirectPresentation(storage); }
#endif
extern "C" void xp_selection_directory(Directory* slot, XpDictionaryRegistry* out) {
  std::construct_at(slot);
  slot->context.resolved = &slot->path;
  *out = DictionaryRegistry::services(slot->context);
}
extern "C" void xp_selection_close(Directory* slot) { std::destroy_at(slot); }
