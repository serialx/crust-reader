namespace {
struct Folders {
  DictionaryRegistry::Context registry;
  std::vector<DictionaryEntry> entries;
};
}  // namespace
void* xp_settings_folders_new(XpDictionaryRegistry* io) {
  auto* folders = new (std::nothrow) Folders;
  if (folders) {
    folders->entries.reserve(8);
    folders->registry.output = &folders->entries;
    *io = DictionaryRegistry::services(folders->registry);
  }
  return folders;
}
size_t xp_settings_folders_sort(void* folders) {
  auto& entries = static_cast<Folders*>(folders)->entries;
  DictionaryRegistry::sortByName(entries);
  return entries.size();
}
const char* xp_settings_folder(const void* folders, size_t index) {
  return static_cast<const Folders*>(folders)->entries[index].name.c_str();
}
void xp_settings_folders_delete(void* folders) { delete static_cast<Folders*>(folders); }
