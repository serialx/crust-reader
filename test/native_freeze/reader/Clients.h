// One process keeps the same renderer while each client takes and gives
// back its widget. The fixture ends at the returned action, before device I/O.
namespace clients {
struct Request {
  const char* title;
  std::initializer_list<const char*> labels;
  const char* body = "";
  bool deferred = false;
};
const Request requests[] = {
    {"Orientation", {"Portrait", "Clockwise", "Inverted", "Counterclockwise"}},
    {"Auto turn", {"Off", "1", "2", "3", "4"}},
    {"Reader font", {"Built in", "SD font"}},
    {"Reader size", {"10", "12", "14"}},
    {"", {"OK"}, "Unable to open book"},
    {"", {"Set time", "OK"}, "Unable to check loan"},
    {"", {"Retry", "OK"}, "Time sync failed"},
    {"Bookmarks", {"Open", "Rename", "Delete"}, "", true},
    {"Delete bookmark", {"Cancel", "Delete"}, "", true},
    {"Clippings", {"Open"}, "", true},
    {"Clippings", {"Open", "Go to passage"}, "", true},
    {"Delete clipping", {"Cancel", "Delete"}, "", true},
    {"Server type", {"First", "Second", "Custom"}},
    {"UI font", {"Small", "Default", "Large"}},
    {"Settings section", {"Cancel", "OK"}, "Confirm edit"},
    {"Filename format", {"Title", "Author", "Both", "Original"}},
};

struct Result {
  OptionPopup* p;
  bool deferred;
  int choice = -1;
  static void commit(void* context, int selected) {
    auto& self = *static_cast<Result*>(context);
    printf("callback active %d retained %d\n", popup_active(self.p), bool(self.p->onSelectCallback));
    self.choice = selected;
    printf("%s %d\n", self.deferred ? "queue" : "apply", selected);
  }
  void take() {
    printf("returned %d %d\n", popup_active(p), choice);
    if (deferred && choice >= 0) printf("apply %d\n", choice);
    choice = -1;
  }
};
uint8_t write(void* context, uint32_t row, XpAppTextSink sink, void* target) {
  auto& r = *static_cast<const Request*>(context);
  assert(row < r.labels.size());
  char local[64];
  snprintf(local, sizeof local, "%s", r.labels.begin()[row]);
  printf("supply %u %s\n", row, local);
  return sink(target, text(local));
}

void present(const Request& request, Result& result, int index) {
  auto labels = request;
  popup_show(result.p, text(request.title), text(request.body), request.labels.size(), index, write, &labels,
             Result::commit, &result);
  state(result.p);
  for (size_t i = 0; i < request.labels.size(); ++i) {
    auto* item = xp_settings_option(result.p, i);
    printf("owned %zu ", i);
    label(text(item));
  }
}

using Owner = std::unique_ptr<OptionPopup, decltype(popup_close)>;
void visit(const Request& request) {
  Result result{nullptr, request.deferred};
  Owner owner(static_cast<OptionPopup*>(popup_open()), popup_close);
  auto* p = owner.get();
  result.p = p;
  if (!p) return;
  for (int i = 0; i < int(request.labels.size()); ++i) {
    present(request, result, i);
    draw(p, *request.body);
    input(p, 4 | 8);
    result.take();
  }
  present(request, result, -1);
  input(p, 8);
  result.take();
  present(request, result, request.labels.size());
  popup_dismiss(p);
  result.take();
}

// Two separately placed widgets, each in the host equivalent of the 180
// words used by Files and Library. Selection alerts use their own heap owner.
void physical(bool library) {
  struct alignas(OptionPopup) Slot {
    uintptr_t words[180];
  } slot;
  static_assert(sizeof(slot.words) >= sizeof(OptionPopup) && alignof(Slot) >= alignof(OptionPopup));
  int chosen = -1;
  const char* choices[] = {"Open", "Remove"};
  auto* p = reinterpret_cast<OptionPopup*>(slot.words);
  createFilePopup(p);
  auto drop = [](OptionPopup* w) {
    renderer.forgetDirectPresentation(w);
    destroyFilePopup(w);
  };
  std::unique_ptr<OptionPopup, decltype(drop)> owner(p, drop);
  printf("place %zu %zu %d\n", sizeof(*p), alignof(OptionPopup), static_cast<void*>(p) == slot.words);
  if (library)
    showLibraryPopup(p, "Library", "Book", choices, 2, &chosen);
  else
    showFilePopup(p, "Book.epub", choices, 2, &chosen);
  draw(p);
  input(p, 1);
  printf("pending %d\n", chosen);
  input(p, 4);
  printf("apply %d\n", chosen);
}
void alert() {
  bool confirmed = false;
  Owner owner(static_cast<OptionPopup*>(popup_open()), popup_close);
  if (!owner) return;
  xp_selection_error(owner.get(), "Cannot look up word", "Back", &confirmed);
  draw(owner.get());
  printf("alert before %d\n", confirmed);
  auto changed = xp_selection_buttons(owner.get(), Input::INPUT_CONFIRM | Input::INPUT_BACK);
  printf("alert after %d %d\n", confirmed, changed);
}

void buttons(int home, int mask) {
  Result result{nullptr, false};
  Owner owner(static_cast<OptionPopup*>(popup_open()), popup_close);
  auto* p = owner.get();
  result.p = p;
  assert(p);
  present(requests[0], result, mask & 1 ? 0 : 3);
  mapped->snap = {};
  mapped->swipe = Swipe::None;
  mapped->buttons = mask;
  XpEpubPopupInput out{};
  mapped->snap.touchHeld = true;
  popup_input(p, home, &out);
  printf("held %d %d %d\n", out.consumed, out.changed, out.active);
  state(p);
  mapped->snap = {};
  popup_input(p, home, &out);
  printf("edges %d %d %d\n", out.consumed, out.changed, out.active);
  state(p);
  result.take();
}

void previousPicture() {
  Owner owner(static_cast<OptionPopup*>(popup_open()), popup_close);
  auto* p = owner.get();
  assert(p);
  show(p, 33, 24);
  draw(p);
  Saved previous(p);
  assert(previous.dialog && previous.dialog->first > 0);
  const auto receipt = *ops.source();
  uint8_t earlier[sizeof pixels];
  memcpy(earlier, pixels, sizeof pixels);
  auto keep = [&] {
    assert(ops.source() && ops.source()->owner == receipt.owner && ops.source()->replay == receipt.replay);
    assert(!memcmp(earlier, pixels, sizeof pixels));
    previous.describe();
  };
  for (const auto& request : requests) {
    auto prepare = [&] {
      Result result{nullptr, false};
      Owner next(static_cast<OptionPopup*>(popup_open()), popup_close);
      if (!next) return;
      result.p = next.get();
      present(request, result, 1);
      Saved proposed(next.get());
      printf("prepared %d\n", bool(proposed.dialog));
    };
    printf("case P replace %s %s %zu\n", request.title, request.body, request.labels.size());
    int count = attempts::observe(0, prepare);
    keep();
    for (int i = 1; i <= count; ++i) {
      printf("case P replace %s %s %zu refuse %d\n", request.title, request.body, request.labels.size(), i);
      attempts::observe(i, prepare);
      keep();
    }
  }

  // Replace the live labels and leave a scroll pending across replay.
  show(p, 17, 0);
  draw(p);
  input(p, 0, Release, -1, -1, Swipe::Up);
  auto pending = p->pendingScroll.load();
  auto* table = p->interactions.publishedData();
  int first = p->firstOption;
  rotation = 1;
  previous.describe();
  replay = &previous;
  int current = rotation;
  rotation = replay->orientation;
  draw(p);
  rotation = current;
  replay = nullptr;
  printf("after replay %d %d %d %d\n", rotation, table == p->interactions.publishedData(), first == p->firstOption,
         pending != 0 && pending == p->pendingScroll);
  rotation = 0;
  draw(p);
  int scrolled = p->firstOption;
  draw(p);
  printf("one swipe %d %d %d\n", scrolled, p->firstOption, p->pendingScroll.load());
}

void run() {
  for (const auto& request : requests) {
    printf("case P client %s %s %zu\n", request.title, request.body, request.labels.size());
    attempts::observe(0, [&] { visit(request); });
    assert(!ops.source());
  }
  for (int home : {0, 1, 5})
    for (int mask = 0; mask < 16; ++mask) {
      printf("case P buttons %d %d\n", home, mask);
      attempts::observe(0, [&] { buttons(home, mask); });
    }
  for (int kind : {0, 1, 2}) {
    auto run = [&] {
      if (kind == 2)
        alert();
      else
        physical(kind == 1);
    };
    printf("case P placement %d\n", kind);
    int count = attempts::observe(0, run);
    for (int i = 1; i <= count; ++i) {
      printf("case P placement %d refuse %d\n", kind, i);
      attempts::observe(i, run);
      assert(!ops.source());
    }
  }
  puts("case P previous");
  previousPicture();
  assert(!ops.source());
}
}  // namespace clients
