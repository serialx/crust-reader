#include <xp_ffi.h>

#include <cassert>
#include <iostream>

#include "Oracle.h"
#include "network/WebDAVHandler.h"

int main() {
  const std::pair<std::string, bool> cases[] = {{"System Volume Information", true},
                                                {"XTCache", true},
                                                {"ordinary", false},
                                                {"XTCacheArchive", false},
                                                {"xtcache", true},
                                                {"SYSTEM VOLUME INFORMATION", true},
                                                {"System Volume Information ", false},
                                                {".hidden", false},
                                                {".", false},
                                                {"", false}};
  for (const auto& [name, system] : cases) {
    assert(xp_system_item_name(reinterpret_cast<const uint8_t*>(name.data()), name.size()) == system);
    const std::string path = "/Books/" + name + "/book.epub";
    const bool dot = !name.empty() && name[0] == '.';
    assert(bool(xp_library_book(reinterpret_cast<const uint8_t*>(path.data()), path.size())) ==
           !(system || (dot && name != ".")));
    oracle::reset();
    oracle::files[path] = {'a'};
    WebServer server;
    server.path = path;
    WebDAVHandler handler;
    handler.handle(server, HTTP_GET, server.path);
    const bool forbidden =
        std::find(oracle::trace.begin(), oracle::trace.end(), "send 403 text/plain Forbidden") != oracle::trace.end();
    assert(forbidden == (system || dot || name == "System Volume Information "));
  }
  for (const char* path :
       {"/CROSSP~1", "/CROSSP~1/WIFI~1.JSO", "/%20.crosspoint./opds.json", "/Books/%20XTCache.%20"}) {
    for (auto method : {HTTP_GET, HTTP_PROPFIND, HTTP_MOVE, HTTP_COPY}) {
      oracle::reset();
      WebServer server;
      server.verb = method;
      if (method == HTTP_MOVE || method == HTTP_COPY) {
        server.headers["Destination"] = path;
      } else {
        server.path = path;
      }
      WebDAVHandler handler;
      handler.handle(server, method, server.path);
      assert(std::find(oracle::trace.begin(), oracle::trace.end(), "send 403 text/plain Forbidden") !=
             oracle::trace.end());
    }
  }
  assert(!xp_system_item_name(nullptr, 0));
  std::cout << "System item policy: " << std::size(cases) << " explicit names, shared predicate/DAV/library agree\n";
}
