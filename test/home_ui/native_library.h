// Frozen resource guard for the historical facade probe.
class LibraryListActivity {
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateMutexStatic(&resourceMutexStorage);
  class ResourceLock {
    SemaphoreHandle_t mutex;

   public:
    explicit ResourceLock(LibraryListActivity& owner) : mutex(owner.resourceMutex) {
      xSemaphoreTake(mutex, portMAX_DELAY);
    }
    ~ResourceLock() { xSemaphoreGive(mutex); }
    ResourceLock(const ResourceLock&) = delete;
    ResourceLock& operator=(const ResourceLock&) = delete;
  };
  size_t windowCount() const;
  int listCount(const XpUiLibraryState* model = nullptr) const;
};
