#pragma once

void CrossPointWebServerActivity::render(RenderLock&&) { std::abort(); }
bool CrossPointWebServerActivity::buildRustScene(XpUiScene&) { std::abort(); }
bool CrossPointWebServerActivity::rustSceneCurrent() const { std::abort(); }
XpUiPaint CrossPointWebServerActivity::rustResources() { std::abort(); }

enum class Scenario { CancelJoin, FailedStart, CancelUpload, CompleteUpload, HotspotAbort, ExplicitStop };

void deliver(ActivityResult result) {
  auto callback = std::exchange(childResult, {});
  assert(callback);
  callback(result);
}

void multipart(CrossPointWebServer& app, bool cancel) {
  auto& server = *app.server;
  server.args["path"] = "/books";
  server.args["overwrite"] = "true";
  server.part.filename = "a.epub";
  auto part = [&](HTTPUploadStatus status, std::string bytes = {}) {
    server.part.status = status;
    server.part.buf = reinterpret_cast<const uint8_t*>(bytes.data());
    server.part.currentSize = bytes.size();
    app.handleUpload(app.upload);
    server.part.buf = nullptr;
  };
  part(UPLOAD_FILE_START);
  input.held = cancel ? 1u << unsigned(MappedInputManager::Button::Back) : 0;
  part(UPLOAD_FILE_WRITE, "new");
  assert(host::connected != cancel);
  part(cancel ? UPLOAD_FILE_ABORTED : UPLOAD_FILE_END);
  if (!cancel) server.routes.at(std::to_string(HTTP_POST) + ":/upload")();
  assert(host::files.at("/books/a.epub")->bytes == (cancel ? "original" : "new"));
  assert(!host::files.contains("/books/a.epub.part"));
}

void run(Scenario scenario) {
  transcript.clear();
  host::files.clear();
  host::add("/", "", true);
  host::add("/books", "", true);
  host::add("/books/a.epub", "original");
  host::connected = true;
  host::failOperation = "http-alloc";
  host::failAfter = scenario == Scenario::FailedStart ? 0 : -1;
  WiFi = {};
  ::WiFi = {};
  input = {};
  nowMs = 100;
  const bool ap = scenario == Scenario::HotspotAbort;
  {
    CrossPointWebServerActivity activity(renderer, input, !ap);
    activity.onEnter();
    assert(!activity.preventAutoSleep() && !activity.skipLoopDelay());
    if (ap) {
      deliver({false, NetworkModeResult{NetworkMode::CREATE_HOTSPOT}});
    } else {
      assert(activity.model.phase == XP_UI_WEB_WIFI);
      deliver({scenario == Scenario::CancelJoin, WifiResult{true, "test", "192.0.2.1"}});
    }
    if (scenario == Scenario::CancelJoin) {
      assert(activity.model.phase == XP_UI_WEB_MODES && !activity.webServer);
      deliver({true, {}});
    } else if (scenario == Scenario::FailedStart) {
      assert(!activity.webServer);
    } else {
      assert(activity.webServer);
      auto& app = *activity.webServer;
      assert(activity.model.phase == XP_UI_WEB_RUNNING && activity.preventAutoSleep() && activity.skipLoopDelay());
      if (ap) {
        std::string start = "START:pending.epub:4:/books";
        app.onWebSocketEvent(1, WStype_TEXT, reinterpret_cast<uint8_t*>(start.data()), start.size());
        uint8_t byte = 1;
        app.onWebSocketEvent(1, WStype_BIN, &byte, 1);
        assert(app.getWsUploadStatus().inProgress && wsUploadFile);
      } else if (scenario == Scenario::ExplicitStop) {
        app.stop();
        assert(!activity.preventAutoSleep() && !activity.skipLoopDelay());
      } else {
        host::httpDispatch = [&] {
          app.suspendTransferServices();
          app.resumeTransferServices();
          multipart(app, scenario == Scenario::CancelUpload);
          // The next update inside the pass sees this release.
          if (scenario == Scenario::CompleteUpload) input.released = 1u << unsigned(MappedInputManager::Button::Back);
        };
        activity.loop();
        assert(!host::httpDispatch && activity.cancelLatch == (scenario == Scenario::CancelUpload));
      }
    }
    activity.onExit();
    assert(!activity.webServer && !activity.preventAutoSleep() && !activity.skipLoopDelay());
    assert(activity.model.phase == XP_UI_WEB_STOPPING && !childResult && !dnsServer);
  }
  assert(!wsUploadFile && !wsUploadInProgress && !host::files.contains("/books/pending.epub"));
  const auto count = [](std::string_view event) { return std::count(transcript.begin(), transcript.end(), event); };
  const auto pumps = scenario == Scenario::CancelUpload ? 1 : scenario == Scenario::CompleteUpload ? 64 : 0;
  assert(count("server-client") == pumps && count("ws-loop") == pumps);
  for (const auto& line : transcript) {
    if (line.starts_with("DBG:WEB:stop() called but already stopped")) {
      std::cout << "already-stopped\n";
    } else if (!line.starts_with("DBG:") && !line.starts_with("route:") && !line.starts_with("collect-header:") &&
               line != "watchdog" && line != "server-client" && line != "ws-loop") {
      std::cout << line << '\n';
    }
  }
}

void check() {
  auto exercise = [](Scenario scenario, const char* name) {
    std::cout << "CASE " << name << '\n';
    run(scenario);
  };
  exercise(Scenario::CancelJoin, "cancel-join");
  exercise(Scenario::FailedStart, "failed-start");
  exercise(Scenario::CancelUpload, "cancel-upload");
  exercise(Scenario::CompleteUpload, "complete-upload");
  exercise(Scenario::HotspotAbort, "hotspot-abort");
  exercise(Scenario::ExplicitStop, "explicit-stop");
}
