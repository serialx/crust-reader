#pragma once
#include <string>
#include <vector>

enum class DocumentMatchMethod { FILENAME, BINARY };
enum class KOReaderServerType { CROSSPOINT, KOSYNC };
struct SyncCredentials {
  KOReaderServerType serverType = KOReaderServerType::CROSSPOINT;
  KOReaderServerType getServerType() const { return serverType; }
  DocumentMatchMethod getMatchMethod() const { return DocumentMatchMethod::FILENAME; }
  std::string account = "reader";
  struct Header {
    std::string name, value;
  };
  bool enabled = true;
  std::vector<Header> customHeaders{2};
  bool getSyncClippings() const { return enabled; }
  bool hasCredentials() const { return true; }
  const std::vector<Header>& getCustomHeaders() const { return customHeaders; }
  bool supportsRichProgress() const { return serverType != KOReaderServerType::KOSYNC; }
  bool supportsExtendedMetadata() const { return false; }
  bool getSendMetadata() const { return false; }
  const std::string& getServerUrl() const {
    static const std::string url = "https://sync.test///";
    return url;
  }
  const std::string& getPassword() const {
    static const std::string pass = "fixture";
    return pass;
  }
  const std::string& getUsername() const { return account; }
  std::string getMd5Password() const { return "key"; }
  std::string getBasicAuthorization() const { return "Basic cmVhZGVyOnBhc3M="; }
  std::string getBaseUrl() const { return "https://sync.test"; }
};
inline SyncCredentials syncCredentials;
#define KOREADER_STORE syncCredentials
