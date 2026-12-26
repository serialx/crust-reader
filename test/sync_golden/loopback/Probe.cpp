#include <Arduino.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <WiFiClient.h>

#include <iostream>

int main(int argc, char** argv) {
  if (argc != 4) return 2;
  loopbackPort = std::stoi(argv[1]);
  accelerateTimeout = std::string(argv[3]) == "timeout";
  KOREADER_STORE.setServerUrl("127.0.0.1:8080/base///");
  KOREADER_STORE.setCredentials("generated", "synthetic");
  KOREADER_STORE.setCustomHeader(0, "X-Test", "public");
  KOREADER_STORE.setCustomHeader(1, "X-Second", "two");
  KOREADER_STORE.setServerType(KOReaderServerType::OTHER);
  KOReaderProgress p{};
  p.document = "abcd";
  p.progress = "/body/DocFragment[3]/body/p[9]";
  p.percentage = .375f;
  auto& metadata = p.metadata.emplace();
  metadata.filename = "sample.epub";
  metadata.title = "A \"quoted\" title";
  metadata.authors = "Public";
  metadata.extraJson = R"({"id":7,"title":"ignored"})";
  metadata.seriesIndex = 1.25f;
  p.position.emplace().xpath = p.progress;
  p.position->paragraphIndex = 9;
  std::string method = argv[2];
  auto result = method == "auth"     ? KOReaderSyncClient::authenticate()
                : method == "create" ? KOReaderSyncClient::createUser()
                : method == "get"    ? KOReaderSyncClient::getProgress("abcd", p)
                                     : KOReaderSyncClient::updateProgress(p);
  std::cout << result << ' ' << KOReaderSyncClient::lastHttpCode << '\n' << p.progress << '\n';
  if (p.position) std::cout << p.position->xpath;
}
