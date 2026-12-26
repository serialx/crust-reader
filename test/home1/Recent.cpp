#include <HalStorage.h>
#include <Logging.h>
#include <RecentBooksStore.h>

#include <cstdio>
#include <string>

int main() {
  using namespace store_test;
  const auto capture = [] {
    for (auto& event : io) printf("%s\n", event.c_str());
    for (auto& line : logs) printf("%s\n", line.c_str());
    auto& data = files[recent_books::PATH];
    fwrite(data.c_str(), 1, data.length(), stdout);
    io.clear();
    logs.clear();
  };
  for (auto value : {"", "{", "null", "{\"books\":[]}", "[1,2]", "{{]"}) {
    files[recent_books::PATH] = value;
    printf("%d\n", xp_recent_load());
    capture();
  }
  for (int i = 0; i < 24; ++i) {
    std::string path = "/Series/" + std::to_string(i) + "\xff.epub";
    files[path] = "book";
    failWrite = i % 6 == 1;
    interruptWrite = i % 7 == 5;
    recent_books::addBook(path, "Book \"title\"\\\n", "글", "");
    capture();
    printf("%d\n", xp_recent_load());
    capture();
    if (i % 3 == 1) {
      recent_books::removeByPath(path);
      capture();
    }
  }
}
