#pragma once
#include <xp_ffi.h>
#include <xp_web.h>

#include <cassert>
#include <cstdlib>
#include <cstring>
#include <string>
#include <utility>

#include "reader_storage.h"

// Run the request handlers against the same card as the clipping store.
struct WebMove {
  WebMove(const std::string& source, const std::string& target) : from(source), to(target) {}
  std::string from, to;
  std::string argument;
  std::string open[2];
  unsigned status = 0;
  std::string mime, body;
  bool changed = false;
  bool overwrite = false;

  void response(unsigned code, const char* type, std::string bytes) {
    assert(!status && open[0].empty() && open[1].empty());
    status = code;
    mime = type;
    body = std::move(bytes);
  }
  void moved(const char* path) {
    assert(!changed && to == path && !fake::files.count(from) && fake::files.count(to));
    changed = true;
  }
  bool http(bool rename) {
    if (argument.empty()) argument = rename ? to.substr(to.rfind('/') + 1) : to.substr(0, to.rfind('/'));
    XpWebServices api{};
    api.argument = [](void* ctx, const char* key) -> XpWebText {
      if (!key) return {};
      auto& r = *static_cast<WebMove*>(ctx);
      const auto& text = !strcmp(key, "path") ? r.from : r.argument;
      return {reinterpret_cast<const uint8_t*>(text.data()), text.size()};
    };
    api.send = [](void* ctx, uint16_t code, const char* type, XpWebText text) {
      static_cast<WebMove*>(ctx)->response(code, type, {reinterpret_cast<const char*>(text.data), text.len});
    };
    api.sensitive = [](void*, const char*) { return false; };
    api.io = [](void* ctx, uint32_t op, uint32_t slot, const char* path, uint8_t*, size_t) -> size_t {
      auto& file = static_cast<WebMove*>(ctx)->open[slot];
      switch (op) {
        case XP_WEB_EXISTS:
          return fake::files.count(path);
        case XP_WEB_OPEN:
          file = path;
          return fake::files.count(path);
        case XP_WEB_IS_DIR:
          return fake::files.at(file)->directory;
        case XP_WEB_CLOSE:
          file.clear();
          return 1;
      }
      std::abort();
    };
    api.book = [](void* ctx, uint32_t op, const char* from, const char* to) {
      auto& r = *static_cast<WebMove*>(ctx);
      assert(op == XP_WEB_BOOK_MOVED && from == r.from);
      r.moved(to);
      return true;
    };
    api.diagnostic = [](void*, uint32_t, XpWebText, XpWebText) {};
    xp_web_files(this, &api, rename ? XP_WEB_RENAME : XP_WEB_MOVE);
    assert(status && mime == "text/plain" && changed == (status == 200));
    if (status == 200) assert(body == (rename ? "Renamed successfully" : "Moved successfully"));
    if (status == 500) assert(body == (rename ? "Failed to rename file" : "Failed to move file"));
    if (status == 409) assert(body == "Target already exists");
    if (status == 400) assert(body == (rename ? "Only files can be renamed" : "Only files can be moved"));
    return status == 200;
  }
  bool dav() {
    XpDavServices api{};
    api.ctx = this;
    api.path = reinterpret_cast<uint8_t*>(from.data());
    api.path_len = from.size();
    api.destination = reinterpret_cast<uint8_t*>(to.data());
    api.destination_len = to.size();
    api.overwrite = overwrite;
    api.operation = [](void* ctx, uint32_t op, size_t, size_t, const uint8_t* data) -> size_t {
      auto& r = *static_cast<WebMove*>(ctx);
      const auto* path = reinterpret_cast<const char*>(data);
      switch (op) {
        case XP_DAV_EXISTS:
          return fake::files.count(path);
        case XP_DAV_OPEN:
          r.open[0] = path;
          return fake::files.count(path);
        case XP_DAV_CLOSE:
          r.open[0].clear();
          return 1;
        case XP_DAV_CHANGED:
          r.moved(path);
          return 0;
        case XP_DAV_REMOVE_BOOK:
          return fake::files.erase(path);
      }
      std::abort();
    };
    api.response = [](void* ctx, uint32_t code, const uint8_t* type, const uint8_t* text) {
      static_cast<WebMove*>(ctx)->response(code, reinterpret_cast<const char*>(type),
                                           reinterpret_cast<const char*>(text));
    };
    XpDavState state{};
    assert(xp_dav_handle(&api, &state, 7));
    assert(status && changed == (status == 201));
    if (status == 201 || status == 204) {
      assert(mime == "text/html" && body.empty());
      return true;
    }
    assert(mime == "text/plain");
    if (status == 500) assert(body == "Move failed");
    if (status == 412) assert(body == "Destination exists and Overwrite is F");
    return false;
  }
};
