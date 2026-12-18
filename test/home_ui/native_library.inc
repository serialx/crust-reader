// Frozen methods for the historical facade and rejection probes.
void LibraryListActivity::promptDeleteBook(const int entry) {
  if (!index.isOpen() || entry < 0 || entry >= bookRowCount()) return;
  std::string path;
  if (!index.path(state.sort, rowFor(entry), path)) {
    LOG_ERR("LIB", "cannot resolve path for row %d", entry);
    return;
  }
  std::string title;
  std::string author;
  rowTextFor(entry, title, author);
  promptDeleteBookByPath(path, title);
}


void LibraryListActivity::promptDeleteBookByPath(const std::string& path, const std::string& title) {
  // The dialog and the delete both want the card; reopen when we resume.
  index.close();
  auto confirmation = makeUniqueNoThrow<DeleteConfirmation>(renderer, mappedInput, tr(STR_DELETE_ITEM_CONFIRM), title);
  if (!confirmation) {
    LOG_ERR("LIB", "OOM: delete confirmation");
    if (!index.open()) LOG_ERR("LIB", "cannot reopen library index");
    return;
  }

  startActivityForResult(std::move(confirmation), [this, path](const ActivityResult& result) {
    swallowHeldReleases();
    {
      // Same lock rationale as onEnter: the walk wants the card to itself, and
      // the render task must not read the index (or the filter) around the
      // rebuild.
      RenderLock lock(*this);
      if (!result.isCancelled) {
        LOG_DBG("LIB", "deleting %s", path.c_str());
        removeBook(path, true);
        if (rebuildIndex() == Rebuild::AwaitInput) return;  // cppcheck-suppress knownConditionTrueFalse
      }
      if (!index.open()) LOG_ERR("LIB", "cannot reopen library index");
      if (!result.isCancelled) {
        resetAfterRebuild();
      }
    }
    if (!result.isCancelled) {
      event(XP_UI_LIBRARY_CLOSE_REVEAL);
      requestUpdate(true);
    }
  });
}


void LibraryListActivity::promptRemoveRecentBook(const std::string& path, const std::string& title) {
  const bool reopenIndex = index.isOpen();
  index.close();
  auto confirmation =
      makeUniqueNoThrow<ConfirmationActivity>(renderer, mappedInput, tr(STR_REMOVE_FROM_RECENTS), title);
  if (!confirmation) {
    LOG_ERR("LIB", "OOM: recent removal confirmation");
    if (reopenIndex && !index.open()) LOG_ERR("LIB", "cannot reopen library index");
    return;
  }

  startActivityForResult(std::move(confirmation), [this, path, reopenIndex](const ActivityResult& result) {
    swallowHeldReleases();
    RenderLock lock(*this);
    if (reopenIndex && !index.open()) LOG_ERR("LIB", "cannot reopen library index");
    if (!result.isCancelled && removeBook(path, false)) {
      resolvePinned();
      event(XP_UI_LIBRARY_CLOSE_REVEAL);
      event(XP_UI_LIBRARY_REBUILT, 0, listCount());
    }
  });
}


bool LibraryListActivity::event(uint8_t code, int32_t value, uint16_t count, const uint16_t* starts) {
  ModelLock lock(*this);
  if (!xp_ui_library_event(&state, code, value, count, starts)) return false;
  resourcesChanged = true;
  return true;
}


void LibraryListActivity::rustPublished() {
  xp_ui_library_publish(&state, &frame.snapshot, &frame.next, resourcesChanged, &frame.hits, frame.headerControls,
                        frame.headerCount);
  publishedHits = frame.hits;
}


void LibraryListActivity::applyFilter() {
  event(XP_UI_LIBRARY_FILTER_STARTED, !query.empty());
  groupCount = 0;
  filtered.reset();
  filteredCount = 0;
  filterFailed = false;
  if (query.empty()) return;

  std::string needle = query;
  const int total = static_cast<int>(index.bookCount());
  if (total <= 0) return;

  auto matches = makeUniqueNoThrow<uint16_t[]>(static_cast<size_t>(total));
  if (!matches) {
    LOG_ERR("LIB", "cannot allocate %u-byte search result buffer", static_cast<unsigned>(total * sizeof(uint16_t)));
    filterFailed = true;
    return;
  }

  std::string author;
  filteredCount = xp_library_list_filter(&index.data, state.sort, reinterpret_cast<uint8_t*>(needle.data()),
                                         needle.size(), matches.get(), &author, false);
  filtered = std::move(matches);
}


void LibraryListActivity::applyRustEffect(const XpUiEffect& effect) {
  bool longTouch;
  uint8_t feedback;
  {
    ModelLock lock(*this);
    longTouch = nativeLongTouch;
    feedback = touchFeedback;
    touchFeedback = 0;
  }
  if (feedback) haptic_feedback::touchAction(longTouch);
  switch (effect.kind) {
    case XP_UI_SCROLL:
      LOG_DBG("LIST", "%s swipe delta=%d count=%d", name.c_str(), effect.value, listCount());
      break;
    case XP_UI_ACTIVATE:
      openIndexedBook(effect.value);
      break;
    case XP_UI_LIBRARY_OPEN_PINNED:
      if (const auto book = storeBook(effect.value)) openBookByPath(std::string(book->path));
      break;
    case XP_UI_LIBRARY_HOME:
      onGoHome();
      break;
    case XP_UI_LIBRARY_SEARCH:
      openSearch();
      break;
    case XP_UI_LIBRARY_OPTIONS:
      showRecentBookOptions(effect.value);
      break;
    case XP_UI_LIBRARY_DELETE:
      if ((xp_ui_library_flags(&state, 0) & 8) && effect.value < pinnedCount()) {
        if (const auto book = storeBook(effect.value))
          promptDeleteBookByPath(std::string(book->path), std::string(book->title));
      } else
        promptDeleteBook(effect.value);
      break;
    case XP_UI_LIBRARY_COLLAPSE:
      collapseGroups(effect.value);
      break;
    case XP_UI_LIBRARY_EXPAND:
      restoreExpandedList();
      break;
    case XP_UI_LIBRARY_EXPAND_SELECTED:
      expandGroup(effect.value);
      break;
    case XP_UI_LIBRARY_CLEAR_QUERY: {
      ResourceLock lock(*this);
      query.clear();
      applyFilter();
      event(XP_UI_LIBRARY_QUERY_CLEARED);
      requestUpdate();
      break;
    }
    case XP_UI_LIBRARY_SORT: {
      ResourceLock lock(*this);
      if (rustSceneRejected()) {
        requestUpdate();
        return;
      }
      event(XP_UI_LIBRARY_SORT_BEGIN, effect.value);
      applyFilter();
      event(XP_UI_LIBRARY_SORT_FINISH, effect.value);
      refreshOverlap();
      requestUpdate();
      break;
    }
    case XP_UI_LIBRARY_REBUILD:
      promptRebuildIndex();
      break;
  }
}


void LibraryListActivity::openSearch() {
  // No key filtering here on purpose. Greying out the letters that lead nowhere
  // was built, tested on device and removed: a letter you can see but cannot
  // reach reads as a broken keyboard, and the eye keeps returning to it.
  auto keyboard = makeUniqueNoThrow<KeyboardEntryActivity>(renderer, mappedInput, tr(STR_LIBRARY_SEARCH), query, 48,
                                                           InputType::Text);
  if (!keyboard) {
    LOG_ERR("LIB", "OOM: search keyboard");
    return;
  }
  startActivityForResult(std::move(keyboard), [this](const ActivityResult& result) {
    swallowHeldReleases();
    if (result.isCancelled) return;
    ResourceLock lock(*this);
    query = std::get<KeyboardResult>(result.data).text;
    applyFilter();
    event(XP_UI_LIBRARY_QUERY_LOADED, 0, filteredCount);
    requestUpdate();
  });
}


bool LibraryListActivity::collapseGroups(int entry) {
  ResourceLock lock(*this);
  if (rustSceneRejected()) {
    requestUpdate();
    return false;
  }
  if (!groupable() || !buildGroupStarts()) return false;
  if (!event(XP_UI_LIBRARY_COLLAPSED, entry, groupCount, groupStarts.get())) return false;
  requestUpdate();
  return true;
}


void LibraryListActivity::expandGroup(int entry) {
  ResourceLock lock(*this);
  if (rustSceneRejected()) {
    requestUpdate();
    return;
  }
  if (event(XP_UI_LIBRARY_EXPANDED, entry, groupCount, groupStarts.get())) requestUpdate();
}


const char* LibraryListActivity::headerTitle() const {
  if (!frame.headerSearchTitle.empty()) return frame.headerSearchTitle.c_str();
  return frame.snapshot.degraded ? tr(STR_LIBRARY_TITLE_UNSORTED) : tr(STR_LIBRARY);
}


bool LibraryListActivity::buildRustScene(XpUiScene& scene) { return buildRows(scene, nullptr); }


bool LibraryListActivity::buildRows(XpUiScene& scene, RowCuts* cuts) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ::new (&frame.hits) XpUiHomeListHits;
#endif
  ResourceLock resourcesLock(*this);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!replayWindow)
#endif
  {
    frame.headerSearchTitle.clear();
    if (!query.empty()) frame.headerSearchTitle.append("“").append(query).append("”");
  }
  {
    ModelLock lock(*this);
    frame.snapshot = state;
    resourcesChanged = false;
  }
  XpUiLibraryLayout layout{};
  sampleReaderChromeTheme(renderer, layout.theme);
  layout.theme.help_font = SMALL_FONT_ID;
  const auto& m = UITheme::getInstance().getMetrics();
  const auto& tokens = *sharedUiThemeCell().load(std::memory_order_acquire);
  const auto safe = textTarget.deviceContext().safeRect();
  const auto content = UITheme::getContentArea(renderer);
  layout.tabs = {layout.theme.screen,
                 {safe.x, safe.y, safe.width, safe.height},
                 layout.theme.body_font,
                 layout.theme.small_font,
                 static_cast<int16_t>(m.tabBarHeight),
                 static_cast<int16_t>(m.tabSpacing),
                 static_cast<int16_t>(m.contentSidePadding),
                 static_cast<int16_t>(std::max(1, m.headerUnderlineSize)),
                 static_cast<int16_t>(m.verticalSpacing),
                 m.tabPillFullSlot,
                 mappedInput.hasTouch(),
                 tokens.listRowRadius,
                 tokens.bodyText.bold,
                 {0, 0}};
  layout.content = {static_cast<int16_t>(content.x), static_cast<int16_t>(content.y),
                    static_cast<int16_t>(content.width), static_cast<int16_t>(content.height)};
  layout.hints_height = m.buttonHintsHeight;
  layout.corner = bottomCornerClearance();
  RowContext context{*this, cuts};
  const auto resources = rows(context);
  const auto f = facts(&frame.snapshot);
  frame.headerCount = 0;
  if (!frame.commands.ready() && !frame.commands.reserve(48)) return false;
  for (;;) {
    const auto buffer = frame.commands.buffer();
    const auto status =
        xp_ui_library_view(&frame.snapshot, &f, &layout, &resources, &buffer, &frame.next, &frame.hits, &scene);
    if (status == XP_UI_HOME_VIEW_OK) {
#if defined(ENABLE_SERIAL_LOG) && LOG_LEVEL >= 2
      if (f.books) {
        const int next = frame.next.list.drawn;
        const int loadedRows = winItems.size();
        LOG_DBG("LIB", "page tab=%d top=%d full=%d loaded=%d body=%d..%d next=%d title=%s", frame.snapshot.active_tab,
                windowStart, next, loadedRows, frame.next.body.y, frame.next.body.y + frame.next.body.h,
                next < loadedRows ? windowStart + next : -1, next < loadedRows ? winTitles[next].c_str() : "<none>");
        LOG_DBG("LIB", "page first=%d title=%s", loadedRows > 0 ? windowStart : -1,
                loadedRows > 0 ? winTitles[0].c_str() : "<none>");
      }
#endif
      return true;
    }
    if (status != XP_UI_HOME_VIEW_CAPACITY || !frame.commands.grow()) return false;
  }
}


XpUiInterest LibraryListActivity::rustInterest(uint32_t now) const {
  auto interest = xp_ui_library_interest(&state, now);
  if (nativeLongPress || nativeLongTouch) {
    interest.held = 0;
    interest.deadline_enabled = 1;
    interest.deadline_ms = now;
  }
  return interest;
}


XpUiEffect LibraryListActivity::updateRust(const XpUiInput& source) {
  auto input = source;
  if (publication.ready && (input.touch_flags || nativeLongTouch || input.swipe == XP_UI_SWIPE_LEFT)) {
    XpUiInteraction hit{};
    const bool alternate = nativeLongTouch || input.swipe == XP_UI_SWIPE_LEFT;
    if (xp_ui_home_list_hit(&publishedHits, alternate ? nativeTouchX : input.touch_x,
                            alternate ? nativeTouchY : input.touch_y, &hit)) {
      input.action = hit.action;
      input.value = hit.value;
    } else
      nativeLongTouch = false;
  }
  const auto f = facts();
  const auto result = xp_ui_library_update(&state, &input, &f, pinnedTotal);
  touchFeedback = result.haptic;
  return result.effect;
}


void LibraryListActivity::rustSceneFailed() {
  nativeLongPress = nativeLongTouch = false;
  touchFeedback = 0;
  state.last_repeat = 0;
}


void LibraryListActivity::cancelRejectedInput(const XpUiInput& input) {
  if (!(input.released & XP_UI_BACK)) return;
  XpUiInput back{};
  back.released = XP_UI_BACK;
  back.held_ms = input.held_ms;
  XpUiEffect effect{};
  {
    ModelLock lock(*this);
    auto f = facts();
    f.long_confirm = f.long_touch = 0;
    effect = xp_ui_library_update(&state, &back, &f, pinnedTotal).effect;
  }
  if (effect.invalidate) requestUpdate();
  applyRustEffect(effect);
}


bool LibraryListActivity::rustSceneCurrent() const {
  return !resourcesChanged && state.active_tab == frame.snapshot.active_tab;
}
