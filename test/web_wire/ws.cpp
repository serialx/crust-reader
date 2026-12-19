#include "WebSockets.h"
#include "WebSocketsServer.h"

int main() {
  std::string wire;
  unsigned clients, split, idle;
  while (std::cin >> clients >> split >> idle >> wire) {
    now = 1;
    wsLastActivity[0] = wsLastActivity[1] = 1;
    std::vector<Pipe> sockets(clients);
    WebSocketsServer server(81);
    std::string calls;
    server.begin();
    server.onEvent([&](uint8_t id, WStype_t type, uint8_t* payload, size_t n) {
      calls += std::to_string(id) + ":" + std::to_string(type) + ":" + hex(bytes(payload, n)) + ";";
      if (type == WStype_BIN) server.sendTXT(id, "PROGRESS:3:3");
    });
    for (auto& socket : sockets) {
      socket.input = unhex(wire);
      socket.split = split;
      Listener::pending.push_back(&socket);
    }
    for (size_t i = 0; i < 1000; i++) {
      server.loop();
      bool busy = false;
      for (auto& socket : sockets) busy |= socket.open && socket.available();
      if (!busy) break;
    }
    if (idle) {
      now += idle;
      closeIdleWsClients(server);
    }
    std::cout << calls;
    for (auto& socket : sockets) std::cout << '|' << socket.open << hex(socket.output);
    std::cout << '\n';
    server.close();
  }
}
