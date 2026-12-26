// Device saved.rs owns two blocks. In the reference, copy the native label
// loans independently. In the candidate run the device copy and release.
struct Dialog {
  char* storage;
  const char* labels[19];
  int first, count;
};
extern "C" void* trace_allocate(size_t bytes) {
  try {
    return attempts::allocate(bytes);
  } catch (const std::bad_alloc&) {
    puts("copy refused");
    return nullptr;
  }
}
extern "C" void trace_release(void* block) { attempts::release(block); }
extern "C" int trace_window(const OptionPopup* p, int* first) {
  int count = ops.visible(p, first);
  printf("window loan %d %d\n", *first, count);
  return count;
}
extern "C" const char* trace_label(const OptionPopup* p, uint32_t index) {
  auto* item = ops.label(p, index);
  printf("loan %u %d ", index, bool(item));
  label(text(item ? item : ""));
  return item;
}
#ifdef LIVE_DIALOG
extern "C" Dialog* trace_copy(const OptionPopup*);
extern "C" void trace_drop_copy(Dialog*, bool);
#else
void trace_drop_copy(Dialog* copy, bool) {
  if (copy->storage) trace_release(copy->storage);
  trace_release(copy);
}
Dialog* trace_copy(const OptionPopup* p) {
  void* raw = trace_allocate(sizeof(Dialog));
  if (!raw) return nullptr;
  auto* copy = new (raw) Dialog{};
  copy->count = trace_window(p, &copy->first);
  int shown = 3 + std::clamp(copy->count - copy->first, 0, 16);
  size_t bytes = 0;
  for (int i = 0; i < shown; ++i) {
    auto* item = trace_label(p, i < 3 ? i - 1 : copy->first + i - 1);
    copy->labels[i] = item;
    if (item) bytes += strlen(item) + 1;
  }
  copy->storage = static_cast<char*>(trace_allocate(bytes));
  if (!copy->storage) {
    trace_drop_copy(copy, false);
    return nullptr;
  }
  char* dst = copy->storage;
  for (auto& item : copy->labels)
    if (item) {
      size_t n = strlen(item) + 1;
      memcpy(dst, item, n);
      item = dst;
      dst += n;
    }
  return copy;
}
#endif

struct Saved {
  const OptionPopup* owner;
  uint8_t orientation;
  int selection;
  Dialog* dialog;
  explicit Saved(const OptionPopup* p) : owner(p), selection(ops.painted(p, &orientation)), dialog(trace_copy(p)) {}
  Saved(const Saved&) = delete;
  ~Saved() { reset(); }
  void reset() {
    if (dialog) trace_drop_copy(dialog, planted("swap-blocks"));
    dialog = nullptr;
  }
  XpAppText get(size_t i) const {
    assert(i < std::size(dialog->labels));
    return text(dialog->labels[i] ? dialog->labels[i] : "");
  }
  void describe() const {
    printf("capture %d %d %d %d\n", selection, orientation, dialog->count, dialog->first);
    for (size_t i = 0; i < std::size(dialog->labels); ++i) {
      printf("saved label %zu %d ", i, bool(dialog->labels[i]));
      label(get(i));
    }
  }
};
