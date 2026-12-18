static void checkBookLifetime() {
  GfxRenderer renderer;
  MappedInputManager input;
  const auto child = [&] {
    return std::make_unique<KOReaderSyncActivity>(renderer, input, "/book.epub", CrossPointPosition{},
                                                  SavedProgressPosition{}, "Chapter");
  };
  scenario = {};
  // A rejected child or pending Wi-Fi request can be destroyed before sync starts.
  child().reset();
  scenario.connected = false;
  {
    auto pending = child();
    pending->onEnter();
    assert(pending->wifiCallback);
  }
  assert(!attempts && !opens && !closes);
  scenario.connected = true;
  scenario.load = false;
  {
    auto failed = child();
    failed->ensureEpubLoaded();
    failed->ensureEpubLoaded();
    assert(!failed->epub && attempts == 1 && !opens && !closes);
  }
  scenario = {};
  for (unsigned cycle = 1; cycle <= 2; ++cycle) {
    auto owner = child();
    owner->onEnter();
    assert(live && owner->epub && opens == cycle && closes == cycle - 1);
    const auto filename = syncSpan(owner->epubPath);
    owner->uploadRecord().write(owner.get(), nullptr, &filename);
    assert(opens == cycle && attempts == cycle + 1);
    if (cycle == 1) {
      owner->performEffect({.kind = XP_UI_CANCEL});
      owner->onExit();
      assert(live);  // The host restart returned. Teardown follows restart.
    } else {
      owner->releaseEpub();
      owner->releaseEpub();
      assert(!live && closes == cycle);
    }
    owner.reset();
    assert(!live && closes == cycle);
  }
  attempts = opens = closes = 0;
}
