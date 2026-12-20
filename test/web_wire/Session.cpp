#include "Idle.inc"
#include "WebSockets.h"
#include "WebSocketsServer.h"
#include "http.cpp"

struct Run {
  WebServer http;
  XpWebLifecycle state{};
  std::unique_ptr<WebSocketsServer> ws;
  Pipe* accepted = nullptr;
  bool active = false, packet = false;
  std::string reply;
  static uintptr_t operation(void* ctx, XpWebLifeOp op) {
    auto& r = *static_cast<Run*>(ctx);
    switch (op) {
      case XP_WEB_LIFE_NETWORK_MODE:
        return 2;
      case XP_WEB_LIFE_HTTP_PRESENT:
        return 1;
      case XP_WEB_LIFE_WS_PRESENT:
        return bool(r.ws);
      case XP_WEB_LIFE_WS_ACTIVE:
      case XP_WEB_LIFE_WS_FILE:
        return r.active;
      case XP_WEB_LIFE_ALLOCATE_WS:
      case XP_WEB_LIFE_RESTART_WS:
        r.ws = std::make_unique<WebSocketsServer>(81);
        return 1;
      case XP_WEB_LIFE_WS_BEGIN:
        wsLastActivity[0] = wsLastActivity[1] = 0;
        r.ws->begin();
        r.ws->onEvent([&r](uint8_t id, WStype_t type, uint8_t* data, size_t n) {
          wsLastActivity[id] = type == WStype_DISCONNECTED ? 0 : now;
          r.http.calls += std::to_string(id) + ":" + std::to_string(type) + ":" + hex(bytes(data, n)) + ";";
          if (type == WStype_BIN) r.ws->sendTXT(id, "PROGRESS:3:3");
        });
        break;
      case XP_WEB_LIFE_UDP_BEGIN:
        return 1;
      case XP_WEB_LIFE_WS_CLOSE:
        r.ws->close();
        r.ws.reset();
        break;
      case XP_WEB_LIFE_ABORT_WS:
        assert(!r.state.running);
        r.active = false;
        r.http.calls += "abort;";
        break;
      case XP_WEB_LIFE_DELAY20:
        delay(20);
        break;
      case XP_WEB_LIFE_DELAY10:
        delay(10);
        break;
      case XP_WEB_LIFE_HTTP_PUMP:
        r.http._hostHeader = "";
        r.http.handleClient();
        if (r.http._currentStatus == HC_NONE) r.accepted->open = false;
        delete[] r.http._currentArgs;
        r.http._currentArgs = nullptr;
        r.http._currentArgCount = 0;
        delete[] r.http._postArgs;
        r.http._postArgs = nullptr;
        r.http._postArgsLen = 0;
        break;
      case XP_WEB_LIFE_WS_PUMP:
        r.ws->loop();
        closeIdleWsClients(*r.ws);
        break;
      case XP_WEB_LIFE_CLOCK:
        return now;
      default:
        break;  // No radio or physical listener in this oracle.
    }
    return 0;
  }
  void run(XpWebLifeAction action) {
    static const XpWebLifeServices services = {operation, [](void*, XpWebLifeLog, uint32_t) {},
                                               [](void* ctx, uint8_t* b, size_t) -> int32_t {
                                                 auto& r = *static_cast<Run*>(ctx);
                                                 if (!r.packet) return -1;
                                                 r.packet = false;
                                                 memcpy(b, "hello", 5);
                                                 return 5;
                                               },
                                               [](void*) -> XpWebText { return {}; },
                                               [](void* ctx, XpWebText a, XpWebText b, XpWebText c) {
                                                 static_cast<Run*>(ctx)->reply =
                                                     bytes(a.data, a.len) + bytes(b.data, b.len) + bytes(c.data, c.len);
                                               }};
    xp_web_lifecycle(this, &services, &state, action, 81);
  }
};
int main() {
  size_t split, quota, count;
  unsigned pause;
  std::string wire, ws;
  char action, mode;
  while (std::cin >> action >> split >> quota >> pause >> mode >> count >> wire >> ws) {
    now = 0;
    oracle::reset();
    oracle::files["/book.epub"] = {'a', 'b', 'c'};
    oracle::dirs = {"/", "/folder"};
    std::vector<Pipe> pipes(count + 1);
    Dispatch dispatch;
    Run r;
    r.accepted = &pipes[0];
    r.packet = count > 1;
    r.http._firstHandler = &dispatch;
    r.http._nullDelay = true;
    r.http.ap = action == 'A';
    r.run(XP_WEB_BEGIN);
    for (size_t i = 0; i <= count; i++) {
      auto& p = pipes[i];
      p.input = (i ? ws : wire) == "-" ? "" : unhex(i ? ws : wire);
      p.split = std::min(split, p.input.size());
      p.pause = pause;
      p.quota = quota;
      p.mode = mode;
      p.open = !p.input.empty();
      if (p.open) (i ? Listener::webSockets : Listener::pending).push_back(&p);
    }
    std::string trace;
    for (int step = 0; step < (action == 'P' ? 40 : count ? 12 : 3); step++) {
      if (!split && step == 1) now = 5000;
      if (!split && step == 2) now = 5001;
      if (step == 10) {
        if (action == 'I' || action == 'J') delay((action == 'I' ? 120000 : 120001) - 5);
        if (action == 'T') {
          r.active = true;
          r.run(XP_WEB_STOP);
        }
        if (action == 'U' || action == 'R') {
          r.active = action == 'U';
          r.run(XP_WEB_SUSPEND);
          r.run(XP_WEB_RESUME);
        }
      }
      r.run(XP_WEB_PUMP);
      trace += std::to_string(now) + ":" + std::to_string(r.http.calls.size()) + ":";
      for (auto& p : pipes) trace += std::to_string(p.connected()) + "-" + std::to_string(p.output.size()) + ",";
      if (!count && !pipes[0].open) break;
    }
    std::cout << r.http.calls << '|' << trace << '|' << hex(r.reply);
    for (auto& p : pipes) std::cout << '|' << hex(p.output);
    std::cout << '|' << r.http.commands << '\n';
    r.run(XP_WEB_STOP);
  }
}
