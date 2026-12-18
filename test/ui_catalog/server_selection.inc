#include <xp_ui_catalog.h>

#include <cassert>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <memory>
#include <string>
#include <variant>

#define LOG_ERR(...) ((void)0)
struct KeyboardResult {
  std::string text;
};
struct ActivityResult {
  bool isCancelled;
  std::variant<KeyboardResult> data;
};
struct ResourceLock {
  explicit ResourceLock(auto&) {
    assert(!held);
    held = true;
  }
  ~ResourceLock() { held = false; }
  static inline bool held = false;
};
struct ModelLock {
  explicit ModelLock(auto&) {
    assert(!held);
    held = true;
  }
  ~ModelLock() { held = false; }
  static inline bool held = false;
};
std::string trace;
struct {
  int rows[2] = {17, 42};
  int getCount() { return 2; }
  const int* getServer(size_t index) { return index < 2 ? rows + index : nullptr; }
  void loadFromFile() {
    assert(ResourceLock::held && !ModelLock::held);
    trace += "load ";
  }
} OPDS_STORE;
struct OpdsBookBrowserActivity {
  static inline bool fail = false;
  static void* operator new(size_t size) {
    if (fail) std::abort();
    return ::operator new(size);
  }
  static void operator delete(void* p) { ::operator delete(p); }
  OpdsBookBrowserActivity(int, int, int row) { assert(row == 42); }
};
struct {
  void replaceActivity(std::unique_ptr<OpdsBookBrowserActivity> browser) {
    assert(browser);
    trace += "browse ";
  }
} activityManager;
struct OpdsSettingsActivity {
  int index;
  OpdsSettingsActivity(int, int, int i) : index(i) {}
};
bool reject = false;
template <class T, class... Args>
std::unique_ptr<T> makeUniqueNoThrow(Args... args) {
  static_assert(std::is_same_v<T, OpdsSettingsActivity>);
  trace += "checked ";
  return reject ? nullptr : std::make_unique<T>(args...);
}
enum class InputType { Text };
struct KeyboardEntryActivity {
  KeyboardEntryActivity(int, int, int, std::string, int, InputType) {}
};
enum class StrId {
  STR_FMT_AUTHOR_TITLE,
  STR_FMT_TITLE_AUTHOR,
  STR_FMT_TITLE,
  STR_FMT_SERVER_FILENAME,
  STR_OPDS_FILENAME_FORMAT
};
enum class OpdsFilenameFormat { Count };
#define tr(...) 0
std::string normalizeFolder(std::string s) { return s; }
struct {
  char opdsDownloadFolder[64]{};
  uint8_t opdsFilenameFormat = 0;
  void saveToFile() { trace += "save "; }
} SETTINGS;
struct CatalogUiActivity {
  void onEnter() {}
  bool hasUiStorage() const { return true; }
};
struct OpdsServerListActivity : CatalogUiActivity {
  int renderer = 0, mappedInput = 0;
  XpUiCatalogState ui{};
  std::function<void(const ActivityResult&)> callback;
  struct {
    void show(auto...) { trace += "format "; }
  } optionPopup;
  void requestUpdate() {}
  void startActivityForResult(std::unique_ptr<KeyboardEntryActivity>, auto f) {
    trace += "folder ";
    callback = f;
  }
  void startActivityForResult(std::unique_ptr<OpdsSettingsActivity> editor, auto f) {
    trace += "edit" + std::to_string(editor->index) + " ";
    callback = f;
  }
  void resetSelection() {
    assert(ResourceLock::held);
    trace += "reset ";
    xp_ui_catalog_select(&ui, XP_UI_CATALOG_RESET, 0);
  }
  void closeRouting() {
    assert(ResourceLock::held);
    trace += "close ";
  }
  void onEnter();
  void reloadServers(XpUiCatalogSelection);
  int selectedIndex() const { return ui.list.selected; }
  void selectIndex(int i) { xp_ui_catalog_select(&ui, XP_UI_CATALOG_FOLLOW, i); }
  void handleSelection();
  void activateIndex(int);
};
// SERVER_METHODS

int main(int argc, char**) {
  if (argc > 1) {
    OpdsServerListActivity list;
    xp_ui_catalog_init(&list.ui, XP_UI_CATALOG_SERVERS, -1, true);
    OpdsBookBrowserActivity::fail = true;
    list.activateIndex(1);
    return 1;
  }
  for (bool picker : {false, true}) {
    for (bool cancel : {false, true}) {
      OpdsServerListActivity list;
      xp_ui_catalog_init(&list.ui, XP_UI_CATALOG_SERVERS, -1, picker);
      list.onEnter();
      assert(trace == "load reset close ");
      trace.clear();
      list.activateIndex(1);
      if (picker) {
        assert(trace == "browse " && !list.callback);
        trace.clear();
        list.activateIndex(-1);
        assert(trace.empty() && !list.callback);
        reject = true;
        list.activateIndex(2);
        assert(trace == "checked " && !list.callback);
        reject = false;
      } else {
        assert(trace == "edit1 ");
        list.callback({cancel});
        assert(trace == "edit1 load reset close " && list.ui.list.selected == 0);
      }
      trace.clear();
      list.activateIndex(2);
      assert(list.ui.list.selected == 2);
      list.callback({cancel});
      assert(trace == (picker ? "checked edit-1 load close " : "edit-1 load reset close "));
      assert(list.ui.list.selected == (picker ? 2 : 0));
      trace.clear();
      if (!picker) {
        list.activateIndex(3);
        list.callback({true});
        list.activateIndex(4);
        assert(trace == "folder format ");
        trace.clear();
      }
    }
  }
}
