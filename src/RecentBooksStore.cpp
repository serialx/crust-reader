#include "RecentBooksStore.h"

#include <HalStorage.h>
#include <Logging.h>

#include <mutex>

namespace {
enum class Event : uint32_t { Loaded, Empty, Parse, Write, Remove, Allocation };
void diagnostic(uint32_t event, size_t value, XpStoreBytes path) {
  switch (static_cast<Event>(event)) {
    case Event::Loaded:
      LOG_DBG("RBS", "Recent books loaded from file (%d entries)", static_cast<int>(value));
      break;
    case Event::Empty:
      LOG_ERR("PERSIST", "Failed to read %s (empty)", recent_books::PATH);
      break;
    case Event::Parse: {
      constexpr const char* names[] = {"Ok", "EmptyInput", "IncompleteInput", "InvalidInput", "NoMemory", "TooDeep"};
      LOG_ERR("PERSIST", "JSON parse error in %s: %s", recent_books::PATH, names[value]);
      break;
    }
    case Event::Write:
      LOG_ERR("PERSIST", "Failed to write %s", recent_books::PATH);
      break;
    case Event::Remove:
      LOG_ERR("RBS", "Failed to persist removal of recent book: %.*s", static_cast<int>(path.len),
              path.len ? reinterpret_cast<const char*>(path.data) : "");
      break;
    case Event::Allocation:
      LOG_ERR("RBS", "Failed to allocate %zu bytes", value);
      break;
  }
}
}  // namespace

static_assert(sizeof(String) <= 8 * sizeof(uintptr_t) && alignof(String) <= alignof(uintptr_t));
const XpRecentStorage XP_RECENT_STORAGE{
    [](bool acquire) {
      static std::mutex mutex;
      if (acquire)
        mutex.lock();
      else
        mutex.unlock();
    },
    [](const uint8_t* path) { return Storage.exists(reinterpret_cast<const char*>(path)); },
    [](void* p) {
      auto& data = *static_cast<String*>(p);
      data = Storage.readFile(recent_books::PATH);
      return recent_books::bytes({data.c_str(), data.length()});
    },
    [](void* p) { new (p) String(); },
    [](void* p) { static_cast<String*>(p)->~String(); },
    [](void* p, const uint8_t* data, size_t n) {
      return static_cast<String*>(p)->concat(reinterpret_cast<const char*>(data), n) != 0;
    },
    [] { Storage.mkdir("/.crosspoint"); },
    [](void* p) { return Storage.writeFile(recent_books::PATH, *static_cast<String*>(p)); },
    diagnostic};
