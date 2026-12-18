#pragma once

// Model the framework's order after parsing the request line. Each body callback
// has one buffer loan. A failed parse skips middleware and the final handler.
static void checkRequestPump(CrossPointWebServer& app) {
  app.apMode = true;
  app.registerRoutes();
  auto& server = *app.server;
  using Body = std::function<bool(RequestHandler&)>;
  auto seen = [](std::string_view event) {
    return std::find(host::trace.begin(), host::trace.end(), event) != host::trace.end();
  };
  auto request = [&](HTTPMethod method, const char* uri, unsigned status, Body body = {}, const char* hostName = "") {
    host::trace.clear();
    const auto isResponse = [](const auto& e) { return e.starts_with("response:"); };
    host::httpDispatch = [&] {
      server.requestMethod = method;
      server.requestUri = uri;
      server._hostHeader = hostName;
      RequestHandler* selected = nullptr;
      for (const auto& handler : server.handlers) {
        if (handler->canHandle(server, method, uri)) {
          selected = handler.get();
          break;
        }
      }
      if (body) {
        assert(selected);
        if (!body(*selected)) return;
      }
      auto next = [&] {
        if (!selected || !selected->handle(server, method, uri)) server.fallback();
        return true;
      };
      if (server.middleware)
        server.middleware(server, next);
      else
        next();
      assert(std::count_if(host::trace.begin(), host::trace.end(), isResponse) == 1);
      server.requestUri = "";
    };
    app.handleClient();
    assert(!host::httpDispatch);
    const auto& log = host::trace;
    auto reply = std::find_if(log.begin(), log.end(), isResponse);
    if (status) {
      assert(reply != log.end() && reply->starts_with("response:" + std::to_string(status) + ":"));
      assert(std::find(reply, log.end(), "ws-loop") != log.end());
    } else {
      assert(reply == log.end());
    }
    server.args.clear();
    server.headers.clear();
  };

  request(HTTP_GET, "/api/files", 302, {}, "example.com");
  request(HTTP_GET, "/api/files", 200);
  server.args["path"] = "/books/a.epub";
  request(HTTP_GET, "/download", 200);
  assert(seen("client-write:8:6f726967696e616c"));
  request(HTTP_POST, "/api/fetch", 400);
  request(HTTP_GET, "/api/fonts", 200);
  request(HTTP_GET, "/api/plugins", 200);
  request(HTTP_POST, "/unknown", 404);
  request(HTTP_OPTIONS, "/upload", 200);
  assert(seen("header:DAV:1"));
  request(HTTP_GET, "/books/a%2Eepub", 200);
  assert(seen("client-write:8:6f726967696e616c"));
  request(HTTP_HEAD, "/books/a.epub", 200);
  assert(!seen("client-write:8:6f726967696e616c"));
  for (const auto* depth : {"0", "1"}) {
    server.headers["Depth"] = depth;
    request(HTTP_PROPFIND, "/books", 207);
    assert(seen("next:/books/a.epub") == (depth[0] == '1'));
  }

  server.args["path"] = "/books";
  server.args["overwrite"] = "1";
  request(HTTP_POST, "/upload", 0, [&](RequestHandler& handler) {
    server.part = {UPLOAD_FILE_START, "a.epub"};
    handler.upload(server, "/upload", server.part);
    assert(host::files.contains("/books/a.epub.part"));
    host::cancelled = true;
    uint8_t byte = 'x';
    server.part = {UPLOAD_FILE_WRITE, "a.epub", &byte, 1};
    handler.upload(server, "/upload", server.part);
    assert(!host::connected);
    server.part.status = UPLOAD_FILE_ABORTED;
    handler.upload(server, "/upload", server.part);
    server.part = {};
    return false;
  });
  assert(!host::files.contains("/books/a.epub.part"));
  assert(host::files.at("/books/a.epub")->bytes == "original");
  host::cancelled = false;
  host::connected = true;

  auto multipart = [&](const char* uri, const char* filename, std::string bytes) {
    request(HTTP_POST, uri, 200, [&](RequestHandler& handler) {
      assert(handler.canUpload(server, uri));
      server.part = {UPLOAD_FILE_START, filename};
      handler.upload(server, uri, server.part);
      server.part = {UPLOAD_FILE_WRITE, filename, reinterpret_cast<const uint8_t*>(bytes.data()), bytes.size()};
      handler.upload(server, uri, server.part);
      std::fill(bytes.begin(), bytes.end(), '?');
      server.part.status = UPLOAD_FILE_END;
      handler.upload(server, uri, server.part);
      server.part = {};
      return true;
    });
  };
  server.args["path"] = "/books";
  multipart("/upload", "new.epub", "first");
  assert(host::files.at("/books/new.epub")->bytes == "first");
  server.args["family"] = "Test";
  multipart("/api/fonts/upload", "font.cpfont", std::string("CPFONT\0\0", 8));
  assert(host::files.at("/fonts/Test/font.cpfont")->bytes == std::string("CPFONT\0\0", 8));
  server.args["plugin"] = "test";
  server.args["path"] = "/books/new.txt";
  multipart("/api/plugin-fs", "new.txt", "second");
  assert(host::files.at("/books/new.txt")->bytes == "second");

  const char* path = "/books/new%20book.epub";
  auto put = [&](HTTPRawStatus finish, unsigned status) {
    request(HTTP_PUT, path, status, [&](RequestHandler& handler) {
      assert(handler.canRaw(server, path));
      HTTPRaw raw{RAW_START};
      handler.raw(server, path, raw);
      uint8_t bytes[] = {'a', 'b'};
      raw = {RAW_WRITE, bytes, 2, 2};
      handler.raw(server, path, raw);
      bytes[0] = 'c';
      raw.totalSize += 2;
      handler.raw(server, path, raw);
      raw.status = finish;
      handler.raw(server, path, raw);
      return finish == RAW_END;
    });
  };
  const char* stage = "/books/new book.epub.davtmp";
  put(RAW_ABORTED, 0);
  assert(!host::files.contains("/books/new book.epub") && !host::files.contains(stage));
  host::writeLimit = 1;
  put(RAW_END, 500);
  assert(!host::files.contains("/books/new book.epub") && !host::files.contains(stage));
  host::writeLimit = SIZE_MAX;
  put(RAW_END, 201);
  assert(host::files.at("/books/new book.epub")->bytes == "abcb");
  server.headers["Destination"] = "https://example.test/dest/new%20book.epub";
  request(HTTP_COPY, path, 201);
  server.headers["Destination"] = "/dest/new%20book.epub";
  server.headers["Overwrite"] = "F";
  request(HTTP_MOVE, path, 412);
  assert(host::files.contains("/books/new book.epub"));
  server.headers["Destination"] = "/dest/new%20book.epub";
  request(HTTP_MOVE, path, 204);
  assert(!host::files.contains("/books/new book.epub"));
  assert(host::files.at("/dest/new book.epub")->bytes == "abcb");
  request(HTTP_LOCK, "/dest/new%20book.epub", 200);
  request(HTTP_UNLOCK, "/dest/new%20book.epub", 204);
  request(HTTP_DELETE, "/dest/new%20book.epub", 204);
  request(HTTP_MKCOL, "/dest/new", 201);

  // If replacement lost the old file, the stage is the only recoverable copy.
  host::add("/books/new book.epub", "old");
  host::failOperation = "rename";
  host::failAfter = 0;
  put(RAW_END, 500);
  assert(!host::files.contains("/books/new book.epub") && host::files.at(stage)->bytes == "abcb");
}
