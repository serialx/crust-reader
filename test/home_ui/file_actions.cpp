// The Files callbacks run after the popup and child have released their input.
#include <cstring>
#include <map>
#include <set>

#include "ActivityResult.h"
#include "Utf8.h"

#define LOG_DBG(...) ((void)0)
#define LOG_ERR(...) ((void)0)
using Trace = std::vector<std::string>;
struct Card {
  Trace trace;
  std::set<std::string> paths;
  std::map<std::string, Trace> children;
  std::string fail;
  bool record(const std::string& op) {
    trace.push_back(op);
    return op != fail;
  }
  struct File {
    Card* card;
    std::string path;
    size_t index = 0;
    explicit operator bool() const { return !path.empty(); }
    bool isDirectory() const { return card->children.contains(path); }
    void close() { card->record("close " + path); }
    void rewindDirectory() { index = 0; }
    File openNextFile() {
      const auto& entries = card->children.at(path);
      if (index == entries.size()) return {card, ""};
      return {card, path + (path.back() == '/' ? "" : "/") + entries[index++]};
    }
    void getName(char* out, size_t length) const { snprintf(out, length, "%s", path.c_str() + path.rfind('/') + 1); }
  };
  File open(const std::string& path) { return {this, record("open " + path) && paths.contains(path) ? path : ""}; }
  bool exists(const std::string& path) {
    record("exists " + path);
    return paths.contains(path);
  }
  bool remove(const std::string& path) { return record("remove " + path) && paths.erase(path); }
  bool removeDir(const std::string& path) { return record("cache " + path) && paths.erase(path); }
  bool rmdir(const std::string& path) { return record("rmdir " + path) && paths.erase(path); }
} Storage;

std::string getBookCachePath(const std::string& path) {
  Storage.record("lookup " + path);
  return path + ".cache";
}
void sleepImageChanged(const std::string& path) { Storage.record("sleep " + path); }
namespace ClippingStoreFacade {
bool deleteForFilePath(const std::string& path, const std::string& kind) {
  return Storage.record("clip " + kind + " " + path);
}
bool moveBook(const std::string& from, const std::string& to) {
  if (!Storage.record("move " + from + " " + to)) return false;
  assert(Storage.paths.erase(from) && Storage.paths.insert(to).second);
  return true;
}
}  // namespace ClippingStoreFacade

enum class InputType { Text };
struct ConfirmationActivity {
  std::string subject;
  ConfirmationActivity(int, MappedInputManager&, const char*, std::string subject) : subject(std::move(subject)) {}
};
struct KeyboardEntryActivity {
  std::string stem;
  size_t maximum;
  KeyboardEntryActivity(int, MappedInputManager&, const char*, std::string stem, size_t maximum, InputType)
      : stem(std::move(stem)), maximum(maximum) {}
};
bool denyChild = false;
template <class T, class... Args>
std::unique_ptr<T> makeUniqueNoThrow(Args&&... args) {
  if (denyChild) return nullptr;
  return std::make_unique<T>(std::forward<Args>(args)...);
}
