class FontManifestReader {
 public:
  explicit FontManifestReader(HalFile& file) : input_{&file, readFile, file.size()} {}
  const XpJsonInput& source() const { return input_; }

 private:
  static bool readFile(void* ctx, size_t offset, uint8_t* dest, size_t len) {
    auto& file = *static_cast<HalFile*>(ctx);
    return (file.position() == offset || file.seek(offset)) && file.read(dest, len) == static_cast<int>(len);
  }
  XpJsonInput input_;
};
struct UpdateCanvas {
  const char* name;
  GfxRenderer& renderer;
  MappedInputManager& mappedInput;
  UpdateCanvas(const char*, GfxRenderer&, MappedInputManager&);
  ~UpdateCanvas();
  // RenderLock -> resources -> ModelLock. Never held during panel refresh.
  class ResourceLock {
    SemaphoreHandle_t mutex;

   public:
    explicit ResourceLock(UpdateCanvas&);
    ~ResourceLock();
    ResourceLock(const ResourceLock&) = delete;
    ResourceLock& operator=(const ResourceLock&) = delete;
  };
  XpUiUpdateState painting{};
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateRecursiveMutexStatic(&resourceMutexStorage);
  union {
    XpUiUpdateFeedback next{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    // The active input bank is feedback. Reuse the build bank after publication.
    // The words behind it are the Record in updates/replay.rs.
    struct {
      XpUiListState list;
      uint32_t record[18];
    } completed;
#endif
  };
  std::unique_ptr<XpUiCommand[]> commands;
  uint16_t capacity = 0;

  char percentText[16]{};
  void forget();
  XpUiRect region{};
  void layout(XpUiUpdateLayout&, uint32_t);
  XpUiPaint rustResources();
  int paintedSelectedIndex() const { return next.list.selected; }
  OtaUpdater updater;
  std::string currentVersion, newVersion;
  char bytes[32]{};
  int clearedCount = 0, failedCount = 0;
  std::string resultText;
  const char* latest = nullptr;
  const char* labels[45]{};
  bool reserve(uint16_t);
  const char* text(uint32_t) const;
  const char* screenTitle() const;
  void hints(uint8_t) const;
  MappedInputManager::Labels hintLabels(uint8_t) const;
  enum State {
    WIFI_SELECTION,
    LOADING_MANIFEST,
    GROUP_LIST,
    FAMILY_LIST,
    DOWNLOADING,
    COMPLETE,
    ERROR,
  };

  // Byte offset into stringArena_; 0 is the empty string.
  using StrRef = uint32_t;

  struct ManifestFile {
    StrRef name = 0;
    uint32_t size = 0;
    uint32_t crc32 = 0;
  };

  struct ManifestFamily {
    StrRef name = 0;
    StrRef description = 0;
    // Range into files_, which holds every family's files back to back.
    uint32_t fileStart = 0;
    uint32_t fileCount = 0;
    uint32_t totalSize = 0;
    uint32_t scriptMask = 0;
    bool installed = false;
    bool hasUpdate = false;
  };

  // Manifest strings, null-terminated and packed back to back.
  std::unique_ptr<char[]> stringArena_;
  std::vector<ManifestFamily> families_;
  // Every family's files back to back; sized once from the manifest, so it is
  // allocated nothrow like the arena rather than through vector::reserve.
  std::unique_ptr<ManifestFile[]> files_;
  // Manifest-defined labels are dynamic; cap them at the 32-bit membership
  // mask and retain only labels after parsing so group tags consume no steady-state heap.
  std::vector<StrRef> scriptGroupLabels_;
  // One 4-byte index per manifest family, allocated once and reused for every group.
  std::vector<int> filteredIndices_;

  std::string errorMessage_;
  std::string statusText;
  // Shared cache for group and family rows. It is rebuilt only when the visible
  // list changes, never for cursor movement or tap flash repaints.
  std::vector<std::string> rowLabels_;
  std::vector<freeink::ui::ListItem> rowItems_;
  uint8_t cachedPhase = 255;
  std::atomic<bool> rowsDirty_{true};
  void rebuildRowItems();
  void rebuildGroupRowItems();
  void rebuildFamilyRowItems();
  int paintedRowCount() const { return static_cast<int>(rowItems_.size()); }
  int familyCount() const { return static_cast<int>(families_.size()); }
  void prepareRows();
  bool row(uint16_t, XpUiSettingsRow&) const;
  void prepareText();
  void releaseText();
  const char* dynamicText(uint32_t) const;
  const char* headerSubtitle() const;
  const char* fontConfirmLabel() const;

  // cppcheck-suppress arithOperationsOnVoidPointer // unique_ptr<char[]>::get() is char*, not void*
  const char* str(StrRef ref) const { return stringArena_ ? stringArena_.get() + ref : ""; }
  void clearManifest();
  void setFamilyStatus(ManifestFamily&, bool installed, bool update);
  static bool computeFileCrc32(const char* path, uint32_t& outCrc);
  bool showDownloadAllRow() const;
  bool showUpdateAllRow() const;
  int specialRowCount() const;
  bool isDownloadAllRow(int index) const;
  bool isUpdateAllRow(int index) const;
  int familyIndexFromList(int listIndex) const;
  int listItemCount() const;
  bool hasGroupScreen() const { return !scriptGroupLabels_.empty(); }
  int groupListItemCount() const { return 1 + static_cast<int>(scriptGroupLabels_.size()); }
  int groupMemberCount(int scriptGroupIndex) const;
  void buildFilteredIndices(int groupListIndex);
  size_t totalDownloadSize() const;
  size_t totalUpdateSize() const;
  static std::string formatSize(size_t bytes);
};

UpdateCanvas::UpdateCanvas(const char* title, GfxRenderer& r, MappedInputManager& input)
    : name(title), renderer(r), mappedInput(input) {}

UpdateCanvas::ResourceLock::ResourceLock(UpdateCanvas& owner) : mutex(owner.resourceMutex) {
  xSemaphoreTakeRecursive(mutex, portMAX_DELAY);
}
UpdateCanvas::ResourceLock::~ResourceLock() { xSemaphoreGiveRecursive(mutex); }
UpdateCanvas::~UpdateCanvas() { vSemaphoreDelete(resourceMutex); }


void UpdateCanvas::clearManifest() {
  ResourceLock resources(*this);
  // Swap rather than clear: clear() keeps the capacity, and this runs to hand
  // the heap back while the error screen is up. Reverse allocation order.
  std::vector<int>().swap(filteredIndices_);
  std::vector<ManifestFamily>().swap(families_);
  std::vector<StrRef>().swap(scriptGroupLabels_);
  files_.reset();

  stringArena_.reset();
}

bool UpdateCanvas::showDownloadAllRow() const {
  return std::any_of(filteredIndices_.begin(), filteredIndices_.end(),
                     [&](int familyIndex) { return !families_[familyIndex].installed; });
}

bool UpdateCanvas::showUpdateAllRow() const {
  return std::any_of(filteredIndices_.begin(), filteredIndices_.end(),
                     [&](int familyIndex) { return families_[familyIndex].hasUpdate; });
}

int UpdateCanvas::specialRowCount() const { return (showDownloadAllRow() ? 1 : 0) + (showUpdateAllRow() ? 1 : 0); }

bool UpdateCanvas::isDownloadAllRow(int index) const { return showDownloadAllRow() && index == 0; }

bool UpdateCanvas::isUpdateAllRow(int index) const {
  return showUpdateAllRow() && index == (showDownloadAllRow() ? 1 : 0);
}

int UpdateCanvas::listItemCount() const {
  return filteredIndices_.empty() ? 0 : static_cast<int>(filteredIndices_.size()) + specialRowCount();
}

int UpdateCanvas::familyIndexFromList(const int listIndex) const {
  const int filteredIndex = listIndex - specialRowCount();
  if (filteredIndex < 0 || filteredIndex >= static_cast<int>(filteredIndices_.size())) return -1;
  return filteredIndices_[filteredIndex];
}

int UpdateCanvas::groupMemberCount(const int scriptGroupIndex) const {
  if (scriptGroupIndex < 0 || scriptGroupIndex >= static_cast<int>(scriptGroupLabels_.size())) return 0;
  const uint32_t groupBit = uint32_t{1} << scriptGroupIndex;
  return static_cast<int>(std::count_if(families_.begin(), families_.end(),
                                        [&](const auto& family) { return (family.scriptMask & groupBit) != 0; }));
}

void UpdateCanvas::buildFilteredIndices(const int groupListIndex) {
  ResourceLock resources(*this);
  filteredIndices_.clear();
  filteredIndices_.reserve(families_.size());
  filteredIndices_.resize(families_.size());
  std::iota(filteredIndices_.begin(), filteredIndices_.end(), 0);
  if (groupListIndex <= 0) return;

  const uint32_t groupBit = uint32_t{1} << (groupListIndex - 1);
  std::erase_if(filteredIndices_, [&](int familyIndex) { return !(families_[familyIndex].scriptMask & groupBit); });
}

size_t UpdateCanvas::totalDownloadSize() const {
  return std::accumulate(filteredIndices_.begin(), filteredIndices_.end(), size_t{0}, [&](size_t sum, int familyIndex) {
    return sum + (!families_[familyIndex].installed ? families_[familyIndex].totalSize : 0);
  });
}

size_t UpdateCanvas::totalUpdateSize() const {
  return std::accumulate(filteredIndices_.begin(), filteredIndices_.end(), size_t{0}, [&](size_t sum, int familyIndex) {
    return sum + (families_[familyIndex].hasUpdate ? families_[familyIndex].totalSize : 0);
  });
}


void UpdateCanvas::rebuildRowItems() {
  switch (painting.phase) {
    case GROUP_LIST:
      rebuildGroupRowItems();
      return;
    case FAMILY_LIST:
      rebuildFamilyRowItems();
      return;
    case WIFI_SELECTION:
    case LOADING_MANIFEST:
    case DOWNLOADING:
    case COMPLETE:
    case ERROR:
      rowLabels_.clear();
      rowItems_.clear();
      return;
  }
}

void UpdateCanvas::rebuildGroupRowItems() {
  const int listSize = groupListItemCount();
  rowLabels_.assign(listSize, std::string());
  rowItems_.clear();
  rowItems_.reserve(listSize);
  for (int rowIndex = 0; rowIndex < listSize; rowIndex++) {
    fui::ListItem item;
    item.label = rowIndex == 0 ? labels[0 /* STR_ALL_FONTS */] : str(scriptGroupLabels_[rowIndex - 1]);
    const int memberCount = rowIndex == 0 ? static_cast<int>(families_.size()) : groupMemberCount(rowIndex - 1);
    rowLabels_[rowIndex] = std::to_string(memberCount);
    item.value = rowLabels_[rowIndex].c_str();
    item.actionValue = static_cast<int16_t>(rowIndex);
    rowItems_.push_back(item);
  }
}

void UpdateCanvas::rebuildFamilyRowItems() {
  const int listSize = listItemCount();
  rowLabels_.assign(listSize, std::string());
  rowItems_.clear();
  rowItems_.reserve(listSize);
  for (int i = 0; i < listSize; i++) {
    fui::ListItem item;
    if (isDownloadAllRow(i)) {
      rowLabels_[i] = std::string(labels[17 /* STR_DOWNLOAD_ALL */]) + " (" + formatSize(totalDownloadSize()) + ")";
      item.label = rowLabels_[i].c_str();
    } else if (isUpdateAllRow(i)) {
      rowLabels_[i] = std::string(labels[39 /* STR_UPDATE_ALL */]) + " (" + formatSize(totalUpdateSize()) + ")";
      item.label = rowLabels_[i].c_str();
    } else {
      const auto& family = families_[familyIndexFromList(i)];
      item.label = str(family.name);
      if (family.description != 0) item.subtitle = str(family.description);
      if (family.hasUpdate) {
        item.value = labels[40 /* STR_UPDATE_AVAILABLE */];
      } else if (family.installed) {
        item.value = labels[23 /* STR_INSTALLED */];
      }
    }
    item.actionValue = static_cast<int16_t>(i);
    rowItems_.push_back(item);
  }
}

std::string UpdateCanvas::formatSize(size_t bytes) {
  char buf[32];
  if (bytes >= 1024 * 1024) {
    snprintf(buf, sizeof(buf), "%.1f MB", static_cast<double>(bytes) / (1024.0 * 1024.0));
  } else if (bytes >= 1024) {
    snprintf(buf, sizeof(buf), "%.0f KB", static_cast<double>(bytes) / 1024.0);
  } else {
    snprintf(buf, sizeof(buf), "%zu B", bytes);
  }
  return buf;
}

void UpdateCanvas::prepareRows() {
  if (painting.phase != GROUP_LIST && painting.phase != FAMILY_LIST) {
    cachedPhase = painting.phase;
    return;
  }
  if (rowsDirty_.exchange(false) || cachedPhase != painting.phase) {
    rebuildRowItems();
    cachedPhase = painting.phase;
  }
}
bool UpdateCanvas::row(uint16_t index, XpUiSettingsRow& out) const {
  if (index >= rowItems_.size()) return false;
  const auto& value = rowItems_[index];
  out = {value.label, value.subtitle, value.value, 0, 0, 0, 1, 0};
  return true;
}
const char* UpdateCanvas::headerSubtitle() const {
  if (painting.phase != FAMILY_LIST || !hasGroupScreen()) return nullptr;
  const int group = painting.groups.selected - 1;
  return group >= 0 && group < static_cast<int>(scriptGroupLabels_.size()) ? str(scriptGroupLabels_[group])
                                                                           : labels[0 /* STR_ALL_FONTS */];
}
const char* UpdateCanvas::fontConfirmLabel() const {
  const int index = paintedSelectedIndex();
  if (filteredIndices_.empty()) return "";
  if (isUpdateAllRow(index)) return labels[38 /* STR_UPDATE */];
  if (!isDownloadAllRow(index)) {
    const int family = familyIndexFromList(index);
    if (family >= 0 && families_[family].installed && !families_[family].hasUpdate) return labels[12 /* STR_DELETE */];
  }
  return labels[15 /* STR_DOWNLOAD */];
}

void UpdateCanvas::setFamilyStatus(ManifestFamily& family, bool installed, bool update) {
  ResourceLock resources(*this);
  family.installed = installed;
  family.hasUpdate = update;
  rowsDirty_ = true;
}
void xp_update_counts(const UpdateCanvas* c, uint8_t phase, int* rows, int* families) {
  *families = c->familyCount();
  *rows = phase == UpdateCanvas::GROUP_LIST    ? c->groupListItemCount()
          : phase == UpdateCanvas::FAMILY_LIST ? c->listItemCount()
                                               : 0;
}
struct CatalogLoan {
  char* strings;
  UpdateCanvas::ManifestFile* files;
  uint32_t* groups;
  UpdateCanvas::ManifestFamily* families;
};

bool xp_update_open_manifest(void* file, void* reader, XpJsonInput* input) {
  static_assert(sizeof(FontManifestReader) <= 64 && alignof(FontManifestReader) <= 8);
  auto& f = *new (file) HalFile;
  if (!Storage.openFileForRead("FONT", "/fonts_manifest.tmp", f)) return false;
  *input = (new (reader) FontManifestReader(f))->source();
  return true;
}
void xp_update_close_manifest(void* file, void* reader) {
  if (reader) {
    std::destroy_at(static_cast<FontManifestReader*>(reader));
    static_cast<HalFile*>(file)->close();
  }
  Storage.remove("/fonts_manifest.tmp");
}
bool xp_update_allocate(UpdateCanvas* c, uint32_t bytes, uint32_t files, uint32_t groups, uint32_t families,
                        CatalogLoan* loan) {
  static_assert(sizeof(UpdateCanvas::ManifestFamily) == 28 && sizeof(UpdateCanvas::ManifestFile) == 12);
  c->stringArena_ = makeUniqueNoThrow<char[]>(bytes);
  c->files_ = makeUniqueNoThrow<UpdateCanvas::ManifestFile[]>(files);
  if (!c->stringArena_ || !c->files_) return false;
  c->scriptGroupLabels_.resize(groups);
  c->families_.resize(families);
  c->filteredIndices_.reserve(families);
  loan->strings = c->stringArena_.get();
  loan->files = c->files_.get();
  loan->groups = c->scriptGroupLabels_.data();
  loan->families = c->families_.data();
  return true;
}
void xp_update_rows(UpdateCanvas* c) {
  const size_t n = std::max(c->families_.size() + 2, c->scriptGroupLabels_.size() + 1);
  c->rowLabels_.reserve(n);
  c->rowItems_.reserve(n);
  c->rowsDirty_ = true;
}
void xp_update_clear_rows(UpdateCanvas* c) { c->clearManifest(); }
void xp_update_filter(UpdateCanvas* c, int group) {
  c->buildFilteredIndices(group);
  c->rowsDirty_ = true;
}
int xp_update_index(const UpdateCanvas* c, int row) { return c->familyIndexFromList(row); }
bool xp_update_all_missing(const UpdateCanvas* c, int row) { return c->isDownloadAllRow(row); }
bool xp_update_all_newer(const UpdateCanvas* c, int row) { return c->isUpdateAllRow(row); }
int xp_update_visible(UpdateCanvas* c, size_t i) {
  return i < c->filteredIndices_.size() ? c->filteredIndices_[i] : -1;
}
void xp_update_status(UpdateCanvas* c, int index, bool installed) {
  c->setFamilyStatus(c->families_[index], installed, false);
}
