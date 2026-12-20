#pragma once

#include <FreeInkApp.h>

#include <atomic>
#include <memory>
#include <string>
#include <vector>

#include "CpfontVersion.h"
#include "FontInstaller.h"
// JSON schema version of the fonts.json manifest. The canonical version for
// the build tooling lives in lib/EpdFont/scripts/cpfont_version.py. This
// firmware-side copy must be bumped manually when the firmware is updated to
// support a new manifest schema.
#define FONTS_MANIFEST_VERSION 1

#ifndef FONT_MANIFEST_URL
// Manifest + .cpfont assets are published by .github/workflows/release-fonts.yml
// to the crosspoint-fonts repo under the "sd-fonts-m<META>-b<BIN>" tag. The tag
// pattern must stay in sync with the workflow; it derives its version numbers
// from lib/EpdFont/scripts/cpfont_version.py.
#define FONT_MANIFEST_URL_STRINGIFY_INNER(x) #x
#define FONT_MANIFEST_URL_STRINGIFY(x) FONT_MANIFEST_URL_STRINGIFY_INNER(x)
#define FONT_MANIFEST_URL                                                                                           \
  "https://github.com/crosspoint-reader/crosspoint-fonts/releases/download/sd-fonts-m" FONT_MANIFEST_URL_STRINGIFY( \
      FONTS_MANIFEST_VERSION) "-b" FONT_MANIFEST_URL_STRINGIFY(CPFONT_VERSION) "/fonts.json"
#endif
#include <FreeInkUIGfxRenderer.h>
#include <freertos/semphr.h>
#include <xp_ui_updates.h>

#include "SdCardFontSystem.h"
#include "activities/RustActivityAdapter.h"
#include "network/OtaUpdater.h"

// The Rust session owns this storage until it has detached the last receipt.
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
    struct {
      XpUiListState list;
      ListBandPresentation::Receipt receipt;
      MappedInputManager::Labels footer;
    } completed;
#endif
  };
  std::unique_ptr<XpUiCommand[]> commands;
  uint16_t capacity = 0;

  char percentText[16]{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  static bool freeze(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  static bool describe(void*, const XpUiCommand&, SleepListLeaf&);
  static bool replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);

  ListBandPresentation::Receipt receipt{};
  MappedInputManager::Labels footer{};
  uint32_t previous = 0;
  bool prepareBands(ListBandPresentation&, const XpUiScene&);
  void commit();
#endif
  void forget();
  XpUiRect region{};
  XpUiRect progressRegion(const XpUiScene&);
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
