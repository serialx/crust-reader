// The native copy of the texts of an option popup, on its last revision, 9edf4bd46.
// OptionPopup.h and OptionPopup.cpp held this text. app/epub/option_popup/saved.rs replaces it.
class SavedOptionDialog {
 public:
  static std::unique_ptr<SavedOptionDialog> capture(const OptionPopup&);

 private:
  friend class OptionPopup;
  friend struct ReaderOptionAccess;
  const char* caption() const { return texts[0]; }
  const char* subject() const { return texts[1]; }
  const char* body() const { return texts[2]; }
  size_t optionCount() const { return count; }
  const char* optionLabel(unsigned i) const { return texts[3 + i - firstOption]; }
  const char* texts[3 + OptionPopup::MAX_OPTIONS]{};
  int firstOption = 0;
  size_t count = 0;
  std::unique_ptr<char[]> storage;
};

std::unique_ptr<SavedOptionDialog> SavedOptionDialog::capture(const OptionPopup& popup) {
  auto copy = makeUniqueNoThrow<SavedOptionDialog>();
  if (!copy) return {};
  copy->count = popup.optionCount();
  copy->firstOption = popup.firstOption;
  const size_t rows = std::min<size_t>(copy->count - copy->firstOption, OptionPopup::MAX_OPTIONS);
  copy->texts[0] = popup.caption();
  copy->texts[1] = popup.subject();
  copy->texts[2] = popup.body();
  for (unsigned i = 0; i < rows; ++i) copy->texts[3 + i] = popup.optionLabel(copy->firstOption + i);
  size_t bytes = 0;
  for (const auto* s : copy->texts)
    if (s) bytes += strlen(s) + 1;
  copy->storage = makeUniqueNoThrow<char[]>(bytes);
  if (!copy->storage) return {};
  char* at = copy->storage.get();
  for (auto& s : copy->texts) {
    if (!s) continue;
    const size_t n = strlen(s) + 1;
    memcpy(at, s, n);
    s = at;
    at += n;
  }
  return copy;
}
