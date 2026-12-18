#pragma once
#include <FreeInkUIGfxRenderer.h>
#include <freertos/semphr.h>
#include <xp_ui_catalog.h>

#include <memory>

#include "activities/RustActivityAdapter.h"

class CatalogUiActivity : public RustActivityAdapter {
 public:
  CatalogUiActivity(const char*, GfxRenderer&, MappedInputManager&, XpUiCatalogKind, int index = -1,
                    bool picker = false);
  ~CatalogUiActivity() override;
  void onEnter() override;
  void onExit() override;
  void loop() override;
  void render(RenderLock&&) override;

 protected:
  // RenderLock -> resources -> model. Input takes resources/model only, never
  // RenderLock. Recursive because resource transitions call shared helpers.
  class ResourceLock {
    SemaphoreHandle_t mutex;

   public:
    explicit ResourceLock(CatalogUiActivity& owner) : mutex(owner.resourceMutex) {
      xSemaphoreTakeRecursive(mutex, portMAX_DELAY);
    }
    ~ResourceLock() { xSemaphoreGiveRecursive(mutex); }
    ResourceLock(const ResourceLock&) = delete;
    ResourceLock& operator=(const ResourceLock&) = delete;
  };
  XpUiCatalogState ui{}, paintState{};
#if !FREEINK_BAND_ONLY
  uint32_t downloadVisit = 0;
#endif
  virtual int listCount() const = 0;
  virtual bool rowAt(int, XpUiCatalogRow&) const = 0;
  virtual void prepareRows() {}
  virtual void activateIndex(int) = 0;
  virtual void onBackButton() { finish(); }
  virtual bool handleCustomInput() { return false; }
  virtual const char* headerTitle() const = 0;
  virtual MappedInputManager::Labels footerLabels();
  void drawFooter();
  virtual const char* catalogText(uint32_t) const;
  virtual bool hasSearch() const { return false; }
  virtual uint8_t pageLinks() const { return 0; }
  virtual void pageNumbers(int32_t&, int32_t&) const {}
  virtual void paintCatalogResource(const XpUiCommand&) {}
  virtual void catalogEffect(const XpUiEffect&) {}
  int selectedIndex() const;
  void selectIndex(int);
  void resetSelection();
  void closeRouting();
  bool hasUiStorage() const { return commands != nullptr; }

 private:
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateRecursiveMutexStatic(&resourceMutexStorage);
  Publication publication;
  XpUiListState next{};
  XpUiCatalogHits publishedHits{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct Presented {
    ListBandPresentation::Receipt receipt;
    MappedInputManager::Labels footer;
    const char* title;
    const char* qr;
    uint16_t baseCommands;
    uint8_t popup;
    bool search, saveError;
    char strings[200];
  };
  static_assert(sizeof(Presented) <= sizeof(XpUiCatalogHits));
  union {
    XpUiCatalogHits nextHits{};
    Presented presented;
  };
  struct PopupScene;
  bool buildPopupScene(PopupScene&, const XpUiCatalogState&);
  bool renderCatalogPopup();
  void stageCatalogHits(const XpUiCatalogHits&);
  bool captureCatalogLabels(const XpUiScene&, const char** labels);
  static bool describe(void*, const XpUiCommand&, SleepListLeaf&);
  static bool replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
#else
  XpUiCatalogHits nextHits{};
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  union {
    XpUiCatalogLayout layout{};
    char presentedLayout[sizeof(XpUiCatalogLayout)];
  };
#else
  XpUiCatalogLayout layout{};
#endif
  std::unique_ptr<XpUiCommand[]> commands;
  uint16_t capacity = 0;
  bool buildCatalogScene(XpUiScene&);
  void fillCatalogLayout(XpUiCatalogLayout&);
  XpUiCatalogResources catalogResources();
  std::unique_ptr<char[]> overflowLabels;
  freeink::ui::GfxRendererTarget target;
  bool reserveCommands(uint16_t);
  const char* text(uint32_t) const;
  void paintHeader(XpUiRect);
  __attribute__((noinline)) void paintBrowserHeader();
  __attribute__((noinline)) XpUiRect searchButtonRect(int16_t minimum) const;
  bool buildRustScene(XpUiScene&) override;
  void publishCatalogScene(bool painted);
  void cancelRejectedInput(const XpUiInput&) override;
  XpUiPaint rustResources() override;
  XpUiInterest rustInterest(uint32_t) const override;
  XpUiEffect updateRust(const XpUiInput&) override;
  void applyRustEffect(const XpUiEffect&) override;
};
