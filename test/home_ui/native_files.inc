// Native Files oracle methods at 64d723e08ae84c38dbfe5b9b3a7f45735b0b19b9.
constexpr size_t NAME_BUFFER_SIZE = 500;

std::string getFileExtension(const std::string& filename) {
  if (filename.back() == '/') {
    return "";
  }
  const auto pos = filename.rfind('.');
  return filename.substr(pos);
}

bool FileBrowserActivity::removeDirFile(const std::string& fullPath) {
  auto file = Storage.open(fullPath.c_str());
  if (!file) {
    LOG_ERR("FileBrowser", "Failed to open for metadata clearing: %s", fullPath.c_str());
    return false;
  }

  if (!file.isDirectory()) {
    file.close();
    return removeBookFile(fullPath);
  }
  file.close();

  if (!fileNameBuffer) {
    LOG_ERR("FileBrowser", "fileNameBuffer not allocated");
    return false;
  }

  // Stack of (dirPath, postOrder): postOrder=true means rmdir this path after children are processed.
  std::vector<std::pair<std::string, bool>> stack;
  stack.reserve(16);
  stack.push_back({fullPath, false});

  while (!stack.empty()) {
    auto [currentPath, postOrder] = std::move(stack.back());
    stack.pop_back();

    if (postOrder) {
      if (!Storage.rmdir(currentPath.c_str())) {
        LOG_ERR("FileBrowser", "Failed to rmdir: %s", currentPath.c_str());
        return false;
      }
      continue;
    }

    auto dir = Storage.open(currentPath.c_str());
    if (!dir) {
      LOG_ERR("FileBrowser", "Failed to open dir: %s", currentPath.c_str());
      return false;
    }
    if (!dir.isDirectory()) {
      LOG_ERR("FileBrowser", "Not a directory: %s", currentPath.c_str());
      return false;
    }

    // Push this dir for post-order rmdir (after all children are processed).
    stack.push_back({currentPath, true});

    dir.rewindDirectory();
    for (auto entry = dir.openNextFile(); entry; entry = dir.openNextFile()) {
      entry.getName(fileNameBuffer.get(), NAME_BUFFER_SIZE);
      if (strcmp(fileNameBuffer.get(), ".") == 0 || strcmp(fileNameBuffer.get(), "..") == 0) {
        continue;
      }
      std::string entryPath = currentPath;
      if (entryPath.back() != '/') {
        entryPath += "/";
      }
      entryPath += fileNameBuffer.get();

      const bool isDir = entry.isDirectory();
      entry.close();

      if (isDir) {
        stack.push_back({std::move(entryPath), false});
      } else {
        if (!removeBookFile(entryPath)) {
          LOG_ERR("FileBrowser", "Failed to remove file: %s", entryPath.c_str());
          return false;
        }
      }
    }
  }

  return true;
}

void FileBrowserActivity::deleteSelected() {
  if (listCount() == 0 || state.list.selected < 0 || state.list.selected >= listCount()) return;

  std::string cleanBasePath = basepath;
  if (cleanBasePath.back() != '/') cleanBasePath += "/";
  const std::string entry = files[state.list.selected];
  const std::string fullPath = cleanBasePath + entry;

  auto handler = [this, fullPath](const ActivityResult& res) {
    if (res.isCancelled) {
      LOG_DBG("FileBrowser", "Delete cancelled by user");
      return;
    }

    LOG_DBG("FileBrowser", "Attempting to delete: %s", fullPath.c_str());
    if (!removeDirFile(fullPath)) {
      LOG_ERR("FileBrowser", "Failed to delete: %s", fullPath.c_str());
      return;
    }

    LOG_DBG("FileBrowser", "Deleted successfully");
    {
      RenderLock lock(*this);
      loadFiles();
      loaded(XP_UI_FILE_DELETE);
    }
    requestUpdate(true);
  };

  auto confirmation = makeUniqueNoThrow<ConfirmationActivity>(renderer, mappedInput, tr(STR_DELETE_ITEM_CONFIRM),
                                                              utf8ComposeNfc(entry));
  if (!confirmation) {
    LOG_ERR("FileBrowser", "OOM: delete confirmation");
    return;
  }
  startActivityForResult(std::move(confirmation), std::move(handler));
}

void FileBrowserActivity::startRename() {
  if (listCount() == 0 || state.list.selected < 0 || state.list.selected >= listCount()) return;

  const std::string oldEntry = files[state.list.selected];
  if (oldEntry.back() == '/') return;

  std::string cleanBasePath = basepath;
  if (cleanBasePath.back() != '/') cleanBasePath += "/";
  const std::string oldPath = cleanBasePath + oldEntry;
  const std::string extension = getFileExtension(oldEntry);
  const std::string initialStem = utf8ComposeNfc(oldEntry.substr(0, oldEntry.size() - extension.size()));
  const size_t maxStemLength = NAME_BUFFER_SIZE - extension.size() - 1;
  auto keyboard = makeUniqueNoThrow<KeyboardEntryActivity>(renderer, mappedInput, tr(STR_RENAME), initialStem,
                                                           maxStemLength, InputType::Text);
  if (!keyboard) {
    LOG_ERR("FileBrowser", "OOM: rename keyboard");
    return;
  }
  startActivityForResult(std::move(keyboard), [this, oldPath, oldEntry, extension](const ActivityResult& result) {
    if (result.isCancelled) return;
    renameSelectedFile(oldPath, oldEntry, std::get<KeyboardResult>(result.data).text, extension);
  });
}

void FileBrowserActivity::renameSelectedFile(const std::string& oldPath, const std::string& oldEntry,
                                             const std::string& newStem, const std::string& extension) {
  const std::string newEntry = newStem + extension;
  if (newStem.empty() || newEntry.size() >= NAME_BUFFER_SIZE || !FsHelpers::isSafePathComponent(newEntry)) {
    LOG_ERR("FileBrowser", "Invalid rename target: %s", newEntry.c_str());
    return;
  }
  if (newEntry == utf8ComposeNfc(oldEntry)) return;

  const std::string parentPath = FsHelpers::extractFolderPath(oldPath);
  const std::string newPath = (parentPath == "/" ? parentPath : parentPath + "/") + newEntry;
  if (Storage.exists(newPath.c_str())) {
    LOG_ERR("FileBrowser", "Rename target already exists: %s", newPath.c_str());
    return;
  }

  if (!ClippingStoreFacade::moveBook(oldPath, newPath)) {
    LOG_ERR("FileBrowser", "Failed to rename file: %s -> %s", oldPath.c_str(), newPath.c_str());
    return;
  }

  sleepImageChanged(newPath.c_str());
  {
    RenderLock lock(*this);
    loadFiles();
    loaded(XP_UI_FILE_RENAMED, static_cast<int>(findEntry(newEntry)));
  }
  requestUpdate(true);
}

void FileBrowserActivity::loaded(uint8_t reason, int selected) {
  ModelLock lock(*this);
  xp_ui_file_loaded(&state, reason, selected, fileCount);
}

size_t FileBrowserActivity::findEntry(const std::string& name) const {
  for (size_t i = 0; i < fileCount; ++i) {
    if (name == files[i]) return i;
  }
  return 0;
}

void FileBrowserActivity::activateSelected() {
  XpUiEffect effect{};
  {
    ModelLock lock(*this);
    const auto f = facts(state.list.selected);
    effect = xp_ui_file_activate(&state, &f);
  }
  applyRustEffect(effect);
}

void FileBrowserActivity::showEntryActions() {
  if (mode != Mode::Books || listCount() == 0 || optionPopup.isActive() || state.list.selected < 0 ||
      state.list.selected >= listCount()) {
    return;
  }

  const auto entry = entryName(state.list.selected);
  if (entry.empty() || !fileNameBuffer) return;
  const bool isDirectory = entry.back() == '/';
  const int length = static_cast<int>(entry.size() - isDirectory);
  snprintf(fileNameBuffer.get(), NAME_BUFFER_SIZE, "%.*s", length, entry.data());
  utf8ComposeNfcInPlace(fileNameBuffer.get());
  const char* options[] = {tr(STR_OPEN), tr(STR_DELETE), tr(STR_RENAME)};
  RenderLock lock(*this);
  optionPopup.show("", fileNameBuffer.get(), options, isDirectory ? 2 : 3, 0, [this](const int index) {
    if (index == 0) {
      activateSelected();
    } else if (index == 1) {
      deleteSelected();
    } else if (index == 2) {
      startRename();
    }
  });
  lock.unlock();
  requestUpdate();
}

XpUiFileFacts FileBrowserActivity::facts(int selected) const {
  const bool directory =
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      rebuilding && navigationRows->visible ? navigationRows->selectedFolder :
#endif
                                            selected >= 0 && selected < listCount() &&
                                                entryName(selected).back() == '/';
  return {static_cast<uint16_t>(listCount()),
          static_cast<uint8_t>(basepath == "/"),
          static_cast<uint8_t>(directory),
          static_cast<uint8_t>(nativeLongPress),
          static_cast<uint8_t>(nativeLongTouch),
          static_cast<uint8_t>(mappedInput.hasTouch()),
          0};
}

void FileBrowserActivity::loop() {
  if (optionPopup.handleInput(mappedInput, [this] { requestUpdate(); })) return;
  if (consumeRejectedInput()) return;
  mappedInput.wasSwipe(&nativeTouchX, &nativeTouchY);
  const bool longPress =
      mode == Mode::Books && mappedInput.wasLongPressed(MappedInputManager::Button::Confirm, GO_HOME_MS);
  bool ready;
  {
    ModelLock lock(*this);
    ready = publication.ready;
  }
  const bool longTouch = ready && mappedInput.wasScreenLongPress(nativeTouchX, nativeTouchY);
  {
    ModelLock lock(*this);
    nativeLongPress = longPress;
    nativeLongTouch = longTouch;
  }
  RustActivityAdapter::loop();
}

XpUiInterest FileBrowserActivity::rustInterest(uint32_t now) const {
  auto interest = xp_ui_file_interest(&state, now);
  if (nativeLongPress || nativeLongTouch) {
    interest.held = 0;
    interest.deadline_enabled = 1;
    interest.deadline_ms = now;
  }
  return interest;
}

XpUiEffect FileBrowserActivity::updateRust(const XpUiInput& source) {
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
  auto f = facts(state.list.selected);
  f.touch_directory =
      input.action == 1 && input.value >= 0 && input.value < listCount() && entryName(input.value).back() == '/';
  const auto update = xp_ui_file_update(&state, &input, &f);
  touchFeedback = update.haptic;
  return update.effect;
}

FileBrowserActivity::FileBrowserActivity(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                         std::string initialPath, const Mode mode)
    : RustActivityAdapter("FileBrowser", renderer, mappedInput),
      mode(mode),
      basepath(initialPath.empty() ? "/" : std::move(initialPath)) {}

void FileBrowserActivity::rustSceneFailed() {
  nativeLongPress = nativeLongTouch = false;
  touchFeedback = 0;
  state.list.last_repeat = 0;
}

void FileBrowserActivity::cancelRejectedInput(const XpUiInput& input) {
  if (!(input.released & XP_UI_BACK)) return;
  XpUiInput back{};
  back.released = XP_UI_BACK;
  back.held_ms = input.held_ms;
  XpUiEffect effect{};
  {
    ModelLock lock(*this);
    auto f = facts(state.list.selected);
    f.long_confirm = f.long_touch = 0;
    effect = xp_ui_file_update(&state, &back, &f).effect;
  }
  if (effect.invalidate) requestUpdate();
  applyRustEffect(effect);
}
