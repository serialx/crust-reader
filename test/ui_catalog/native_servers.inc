// Frozen selection and lock-order oracle from 128c22a95, before Rust visits.
void OpdsServerListActivity::onEnter() {
  ResourceLock resources(*this);
  CatalogUiActivity::onEnter();
  if (!hasUiStorage()) return;

  reloadServers(XP_UI_SERVER_ENTER);
}

void OpdsServerListActivity::activateIndex(const int index) {
  selectIndex(index);
  handleSelection();
  requestUpdate();
}

void OpdsServerListActivity::handleSelection() {
  XpUiEffect effect;
  {
    ModelLock lock(*this);
    effect = xp_ui_catalog_select(&ui, XP_UI_SERVER_ACTIVATE, static_cast<int>(OPDS_STORE.getCount()));
  }
  auto resultHandler = [this](const ActivityResult&) {
    ResourceLock resources(*this);
    reloadServers(XP_UI_SERVER_EDITOR_RETURN);
  };
  switch (static_cast<XpUiSelectionAction>(effect.kind)) {
    case XP_UI_SERVER_BROWSE: {
      const auto* server = OPDS_STORE.getServer(static_cast<size_t>(effect.value));
      if (server) {
        activityManager.replaceActivity(std::make_unique<OpdsBookBrowserActivity>(renderer, mappedInput, *server));
      }
      return;
    }
    case XP_UI_SERVER_ADD_FROM_PICKER: {
      auto editor = makeUniqueNoThrow<OpdsSettingsActivity>(renderer, mappedInput, effect.value);
      if (!editor) {
        LOG_ERR("OPS", "OOM: OPDS settings activity");
        return;
      }
      startActivityForResult(std::move(editor), resultHandler);
      return;
    }
    case XP_UI_SERVER_EDIT:
      startActivityForResult(std::make_unique<OpdsSettingsActivity>(renderer, mappedInput, effect.value),
                             resultHandler);
      return;
    case XP_UI_SERVER_FOLDER: {
      auto folderHandler = [this](const ActivityResult& result) {
        if (!result.isCancelled) {
          const auto& kb = std::get<KeyboardResult>(result.data);
          const std::string norm = normalizeFolder(kb.text);
          strncpy(SETTINGS.opdsDownloadFolder, norm.c_str(), sizeof(SETTINGS.opdsDownloadFolder) - 1);
          SETTINGS.opdsDownloadFolder[sizeof(SETTINGS.opdsDownloadFolder) - 1] = '\0';
          SETTINGS.saveToFile();
          requestUpdate();
        }
      };
      startActivityForResult(
          std::make_unique<KeyboardEntryActivity>(renderer, mappedInput, tr(STR_OPDS_DOWNLOAD_FOLDER),
                                                  std::string(SETTINGS.opdsDownloadFolder), 63, InputType::Text),
          folderHandler);
      return;
    }

    case XP_UI_SERVER_FORMAT: {
      static constexpr StrId formatLabels[] = {StrId::STR_FMT_AUTHOR_TITLE, StrId::STR_FMT_TITLE_AUTHOR,
                                               StrId::STR_FMT_TITLE, StrId::STR_FMT_SERVER_FILENAME};
      optionPopup.show(StrId::STR_OPDS_FILENAME_FORMAT, formatLabels, static_cast<int>(OpdsFilenameFormat::Count),
                       SETTINGS.opdsFilenameFormat, [this](int idx) {
                         SETTINGS.opdsFilenameFormat = static_cast<uint8_t>(idx);
                         SETTINGS.saveToFile();
                       });
      requestUpdate();
      return;
    }

    case XP_UI_SELECTION_NONE:
    case XP_UI_SERVER_RELOAD:
    case XP_UI_SERVER_RELOAD_AND_RESET:
      return;
  }
}

void OpdsServerListActivity::reloadServers(XpUiCatalogSelection event) {
  XpUiEffect effect;
  {
    ModelLock lock(*this);
    effect = xp_ui_catalog_select(&ui, event, 0);
  }
  if (effect.kind != XP_UI_SERVER_RELOAD && effect.kind != XP_UI_SERVER_RELOAD_AND_RESET) return;
  OPDS_STORE.loadFromFile();
  if (effect.kind == XP_UI_SERVER_RELOAD_AND_RESET) resetSelection();
  closeRouting();
}

void OpdsServerListActivity::render(RenderLock&& lock) {
  if (optionPopup.processOver(renderer, mappedInput, this)) return;

  // Header via GUI.drawHeader (already FreeInkUI-themed) for the battery
  // indicator; the rest of the screen renders through the base skeleton.
  CatalogUiActivity::render(std::move(lock));
}
