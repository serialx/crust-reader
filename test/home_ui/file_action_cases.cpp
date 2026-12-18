static void choose(FileBrowserActivity& browser, int index) {
  browser.showEntryActions();
  assert(browser.optionPopup.isActive());
  assert(index < int(browser.optionPopup.ownedStrings.size()));
  browser.optionPopup.selectedIndex = index;
  browser.optionPopup.confirmSelection();
  assert(!browser.optionPopup.isActive());
}

static void fileActions() {
  const std::string raw = "cafe\u0301.epub", source = "/책/" + raw;
  const std::string target = "/책/가.epub";
  const std::string move = "move " + source + " " + target;
  ActivityResult cancel;
  cancel.isCancelled = true;
  for (int index : {1, 2}) {
    for (bool deny : {false, true}) {
      Storage = {};
      FileBrowserActivity browser;
      browser.files[1] = raw;
      denyChild = deny;
      choose(browser, index);
      assert(browser.optionPopup.headline == "café.epub");
      if (deny) {
        assert(!browser.deliver);
      } else {
        assert(browser.subject == (index == 1 ? "café.epub" : "café"));
        browser.deliver(cancel);
      }
      assert(Storage.trace.empty());
    }
  }
  denyChild = false;
  FileBrowserActivity empty;
  empty.files.clear();
  empty.showEntryActions();
  assert(!empty.optionPopup.isActive());

  for (const std::string& stem : Trace{"", "a/b", "a\\b", "café", std::string(495, 'a')}) {
    FileBrowserActivity browser;
    browser.files[1] = raw;
    choose(browser, 2);
    assert(browser.maximum == 494);
    browser.deliver(KeyboardResult{stem});
    assert(Storage.trace.empty());
  }
  for (bool occupied : {false, true}) {
    Storage = {};
    Storage.paths = {source};
    if (occupied) Storage.paths.insert(target);
    Storage.fail = move;
    FileBrowserActivity browser;
    browser.basepath = "/책/";
    browser.files[1] = raw;
    choose(browser, 2);
    browser.deliver(KeyboardResult{"가"});
    Trace expected{"exists " + target};
    if (!occupied) expected.push_back(move);
    assert(Storage.trace == expected && Storage.paths.contains(source) && browser.state.list.selected == 1);
  }
  for (const auto& stem : Trace{"가", std::string(491, 'a') + "책"}) {
    Storage = {};
    Storage.paths = {source, "/책/0.epub", "/책/1.epub"};
    FileBrowserActivity browser;
    browser.basepath = "/책";
    browser.files[1] = raw;
    choose(browser, 2);
    const auto to = "/책/" + stem + ".epub";
    browser.deliver(KeyboardResult{stem});
    assert(Storage.trace == Trace({"exists " + to, "move " + source + " " + to, "sleep " + to, "reload", "refresh"}));
    assert(!Storage.paths.contains(source) && Storage.paths.contains(to));
    assert(browser.state.list.selected == 2 && browser.files[2] == stem + ".epub");
  }

  const std::string cache = source + ".cache";
  const Trace deletion{"open " + source,  "close " + source, "lookup " + source, "remove " + source,
                       "sleep " + source, "exists " + cache, "cache " + cache,   "clip epub " + source,
                       "reload",          "refresh"};
  // A cache error is nonfatal. A clipping failure leaves the book removed and the old list published.
  struct Failure {
    std::string operation;
    bool bookLeft, cacheLeft, reload;
  };
  for (const Failure& failure :
       {Failure{"open " + source, true, true, false}, Failure{"remove " + source, true, true, false},
        Failure{"cache " + cache, false, true, true}, Failure{"clip epub " + source, false, false, false},
        Failure{"", false, false, true}}) {
    Storage = {};
    Storage.paths = {source, cache};
    Storage.fail = failure.operation;
    FileBrowserActivity browser;
    browser.basepath = "/책";
    browser.files[1] = raw;
    choose(browser, 1);
    browser.deliver(ActivityResult{});
    const auto stop = std::find(deletion.begin(), deletion.end(), failure.operation);
    assert(failure.reload || stop != deletion.end());
    assert(Storage.trace == Trace(deletion.begin(), failure.reload ? deletion.end() : stop + 1));
    assert(Storage.paths.contains(source) == failure.bookLeft);
    assert(Storage.paths.contains(cache) == failure.cacheLeft);
    assert(browser.files.empty() == failure.reload && browser.state.list.selected == (failure.reload ? 0 : 1));
  }

  for (bool rejected : {false, true}) {
    Storage = {};
    Storage.paths = {"/책/", "/책/sub", "/책/sub/a.epub"};
    Storage.children = {{"/책/", {".", "..", "sub"}}, {"/책/sub", {"a.epub"}}};
    FileBrowserActivity browser;
    browser.files[1] = "책/";
    choose(browser, 1);
    assert(browser.optionPopup.headline == "책" && browser.optionPopup.ownedStrings.size() == 2);
    assert(browser.subject == "책/");
    if (rejected) Storage.fail = "rmdir /책/sub";
    browser.deliver(ActivityResult{});
    Trace expected{"open /책/",
                   "close /책/",
                   "open /책/",
                   "close /책/sub",
                   "open /책/sub",
                   "close /책/sub/a.epub",
                   "lookup /책/sub/a.epub",
                   "remove /책/sub/a.epub",
                   "sleep /책/sub/a.epub",
                   "exists /책/sub/a.epub.cache",
                   "clip epub /책/sub/a.epub",
                   "rmdir /책/sub"};
    if (!rejected) expected.insert(expected.end(), {"rmdir /책/", "reload", "refresh"});
    assert(Storage.trace == expected);
    if (rejected)
      assert(Storage.paths == std::set<std::string>({"/책/", "/책/sub"}));
    else
      assert(Storage.paths.empty());
  }
}
