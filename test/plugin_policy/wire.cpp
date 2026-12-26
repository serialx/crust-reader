#include <HalStorage.h>
#include <WiFiClient.h>
#include <components/UITheme.h>

#include <csignal>
#include <cstdio>

#include "util/PluginEvents.h"

int main(int argc, char** argv) {
  if (argc < 4) return 2;
  signal(SIGPIPE, SIG_IGN);
  loopbackPort = std::stoi(argv[1]);
  accelerateTimeout = argc == 5;
  oracle::dirs = {"/plugins", "/plugins/p"};
  const auto put = [](const char* leaf, const std::string& data) {
    oracle::files[std::string("/plugins/p/") + leaf] = {data.begin(), data.end()};
  };
  put("device.json", R"({
    "token":{"file":"token.json"},
    "auth":{"type":"password","request":{"url":"http://127.0.0.1/session","body":"mode=fixture"}},
    "events":{"reader.exit":{"request":{"url":"http://127.0.0.1/report?q={event.book}",
      "method":"PUT","headers":{"Authorization":"Bearer {token}","X-Id":"{event.id}"},
      "body":"{event.book}|{event.percent}"}}}})");
  put("token.json", R"({"token":"fixture"})");
  put("events.jsonl", R"({"e":"reader.exit","id":"test-42","vars":{"book":"A é","percent":57}})"
                      "\n");
  pluginevents::refreshSubscriptions();
  pluginevents::drain(nullptr, 4, {4, 15000});
  puts(oracle::files.count("/plugins/p/events.jsonl") ? "pending" : "delivered");
}
