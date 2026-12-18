int main() {
  // Only the painted frame supplies header controls. Stale scroll feedback is ignored.
  {
    LibraryListActivity owner;
    owner.frame.headerCount = 1;
    owner.frame.headerControls[0].action = 6;
    owner.frame.next.list.top = 7;
    owner.rustPublished();
    assert(owner.state.lists[0].top == 0);
    assert(owner.publishedHits.control_count == 1 && owner.publishedHits.controls[0].action == 6);
    assert(owner.collapseGroups(3));
    assert(owner.state.lists[0].selected == 2);
    owner.resourcesChanged = false;
    owner.expandGroup(2);
    assert(!owner.resourcesChanged && owner.state.collapsed);
    owner.expandGroup(1);
    assert(owner.resourcesChanged && !owner.state.collapsed);
    assert(owner.state.lists[0].selected == 3 && owner.state.lists[0].top == 2);
  }
  // Reject while an action is waiting for construction's resource lock.
  for (int action : {0, 1, 2}) {
    LibraryListActivity owner;
    owner.state.collapsed = action == 1;
    const auto before = owner.state;
    watchedMutex = owner.resourceMutex;
    waitingForResource = false;
    std::unique_lock held(*owner.resourceMutex);
    auto input = std::async(std::launch::async, [&] {
      if (action == 0) owner.collapseGroups(2);
      if (action == 1) owner.expandGroup(0);
      if (action == 2) owner.applyRustEffect(XpUiEffect{1, XP_UI_LIBRARY_SORT, 0, {0, 0}});
    });
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    while (!waitingForResource && std::chrono::steady_clock::now() < deadline) std::this_thread::yield();
    assert(waitingForResource);
    owner.sceneFailed = true;
    held.unlock();
    input.get();
    watchedMutex = nullptr;
    assert(std::memcmp(&before, &owner.state, sizeof(before)) == 0);
    owner.sceneFailed = false;
    if (action == 0) assert(owner.collapseGroups(2));
    if (action == 1) owner.expandGroup(0);
    if (action == 2) owner.applyRustEffect(XpUiEffect{1, XP_UI_LIBRARY_SORT, 0, {0, 0}});
    assert(std::memcmp(&before, &owner.state, sizeof(before)) != 0);
  }
  // Mutate every formerly RenderLock-serialized path while rendering is paused
  // first at resource validation/painting, then inside synchronous refresh.
  for (bool painting : {false, true}) {
    LibraryListActivity library;
    library.query = std::string(180, 'q');
    library.applyFilter();
    library.openSearch();
    std::atomic<bool> paused{false}, finish{false};
    std::thread render([&] {
      LibraryListActivity::RenderLock lock(library);
      XpUiScene scene{};
      assert(library.buildRustScene(scene));
      const char* title = library.headerTitle();
      const char* row = library.winTitles[0].c_str();
      const std::string expectedTitle = title, expectedRow = row;
      paused = true;
      while (!finish) std::this_thread::yield();
      if (painting) {
        assert(std::string(title) == expectedTitle);
        assert(std::string(row) == expectedRow);
        assert(std::string(library.headerTitle()) == expectedTitle);
      }
      // Old viewport feedback must not overwrite a newer filter/group transaction.
      LibraryListActivity::ModelLock modelLock(library);
      library.frame.next.list.top = 99;
      library.rustPublished();
    });
    while (!paused) std::this_thread::yield();
    auto polling = std::async(std::launch::async, [&] {
      // Confirm releases are routed by the production effect handler in order.
      for (int tab : {1, 2, 0}) {
        for (bool release : {false, true}) {
          XpUiInput input{};
          input.pressed = release ? 0 : XP_UI_CONFIRM;
          input.released = release ? XP_UI_CONFIRM : 0;
          const auto facts = library.facts(&library.state);
          const auto result = xp_ui_library_update(&library.state, &input, &facts, 0);
          library.applyRustEffect(result.effect);
        }
        assert(library.state.active_tab == tab);
      }
      XpUiInput down{};
      down.pressed = XP_UI_NAV_NEXT;
      const auto facts = library.facts(&library.state);
      library.applyRustEffect(xp_ui_library_update(&library.state, &down, &facts, 0).effect);
      assert(library.state.lists[0].selected == 1);
      XpUiEffect clear{};
      clear.kind = XP_UI_LIBRARY_CLEAR_QUERY;
      library.applyRustEffect(clear);
      library.searchResult(ActivityResult{false, KeyboardResult{std::string(160, 'n')}});
      library.collapseGroups(2);
      library.expandGroup(0);
    });
    const bool ingested = polling.wait_for(std::chrono::milliseconds(200)) == std::future_status::ready;
    finish = true;
    render.join();
    polling.get();
    assert(ingested && "Library input waited for painting or panel refresh");
    assert(library.state.active_tab == 0);
    assert(library.state.lists[0].top != 99);
    assert(library.query == std::string(160, 'n'));
  }
  // Mutations wait for construction's borrowed filter use, then proceed before
  // painting. This is a deterministic overlap test, not firmware timing evidence.
  LibraryListActivity library;
  library.applyFilter();
  building = finishBuild = false;
  auto render = std::async(std::launch::async, [&] {
    XpUiScene s{};
    return library.buildRustScene(s);
  });
  while (!building) std::this_thread::yield();
  auto mutate = std::async(std::launch::async, [&] {
    XpUiEffect effect{};
    effect.kind = XP_UI_LIBRARY_CLEAR_QUERY;
    library.applyRustEffect(effect);
  });
  assert(mutate.wait_for(std::chrono::milliseconds(30)) == std::future_status::timeout);
  finishBuild = true;
  assert(render.get());
  mutate.get();
  XpUiScene stable{};
  assert(library.buildRustScene(stable));
  library.frame.next.list.top = 7;
  library.rustPublished();
  assert(library.state.lists[0].top == 7);
  failBuild = true;
  assert(!library.buildRustScene(stable));
  auto afterFailure = std::async(std::launch::async, [&] {
    XpUiEffect effect{};
    effect.kind = XP_UI_LIBRARY_CLEAR_QUERY;
    library.applyRustEffect(effect);
  });
  assert(afterFailure.wait_for(std::chrono::milliseconds(200)) == std::future_status::ready);
  afterFailure.get();
}
