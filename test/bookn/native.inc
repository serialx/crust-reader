static void exercise(const char* path) {
  GfxRenderer renderer;
  XpUiReaderListState initial{};
  xp_ui_reader_list_init(&initial, 0);
  auto end = makeUniqueNoThrow<EndOfBookOptions>(renderer, initial);
  if (!end) return trace("owner refused");
  assert(!end->menuActive());
  end->loadOnce(std::string(path), "Home");
  end->loadOnce(std::string(path), "Changed");
  XpEpubEndView view{};
  end->view(XP_EPUB_END_SNAPSHOT, view);
  assert(end->menuActive() == (view.count != 0));
  for (unsigned i = 0; i < view.count; ++i) trace("row %.*s", int(view.labels[i].len), view.labels[i].data);
  end->view(XP_EPUB_END_KEEP, view);
  trace("source %.*s", int(view.labels[0].len), view.labels[0].data);
  if (!view.count) return;
  removed = true;
  auto key = [&](XpUiInput input) {
    auto loan = end->lockInput();
    auto result = xp_ui_reader_end_update(&loan, &input);
    auto selected = loan.list->selected;
    std::string target;
    end->finishInput(loan, result, target);
    trace("action %d selected %d", int(result.action), int(selected));
    if (result.open_row >= 0) Storage.open(target.c_str());
  };
  auto commit = [&] {
    end->view(XP_EPUB_END_LOCK_VIEW, view);
    end->view(XP_EPUB_END_COMMIT, view);
  };
  drive(key, commit, [&] { end->view(XP_EPUB_END_REJECT, view); }, view.count);
}
