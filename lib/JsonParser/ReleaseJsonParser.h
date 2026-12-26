#pragma once
#include <StreamingJsonParser.h>

#include <cstdlib>
#include <cstring>

// The SDK owns tokenization. The release fields live in the same allocation as
// its token buffer. No callback retains a token or a reference to the parser.
struct XpReleaseFields {
  char tag[32], url[512], name[48], candidate[512], wanted[48];
  size_t size, candidateSize;
  bool tagFound, firmwareFound;
  uint8_t depth, assetDepth, position, key;
};
extern "C" {
void xp_release_asset(XpReleaseFields*, const char*, size_t);
void xp_release_key(void*, const char*, size_t);
void xp_release_string(void*, const char*, size_t);
void xp_release_number(XpReleaseFields*, size_t);
void xp_release_scalar(void*);
void xp_release_open(void*);
void xp_release_close(void*);
void xp_release_array(void*);
void xp_release_end_array(void*);
}

class ReleaseJsonParser {
 public:
  ReleaseJsonParser()
      : parser(JsonCallbacks{&fields, xp_release_key, xp_release_string,
                             [](void* p, const char* s, size_t) {
                               xp_release_number(static_cast<XpReleaseFields*>(p), strtoul(s, nullptr, 10));
                             },
                             [](void* p, bool) { xp_release_scalar(p); }, xp_release_scalar, xp_release_open,
                             xp_release_close, xp_release_array, xp_release_end_array}) {
    setFirmwareAssetName("firmware.bin");
  }
  ReleaseJsonParser(const ReleaseJsonParser&) = delete;
  ReleaseJsonParser& operator=(const ReleaseJsonParser&) = delete;
  void reset() {
    parser.reset();
    char wanted[sizeof(fields.wanted)];
    memcpy(wanted, fields.wanted, sizeof(wanted));
    fields = {};
    memcpy(fields.wanted, wanted, sizeof(wanted));
  }
  void feed(const char* data, size_t len) { parser.feed(data, len); }
  void setFirmwareAssetName(const char* name) { xp_release_asset(&fields, name, strlen(name)); }
  bool foundTag() const { return fields.tagFound; }
  bool foundFirmware() const { return fields.firmwareFound; }
  const char* getTagName() const { return fields.tag; }
  const char* getFirmwareUrl() const { return fields.url; }
  size_t getFirmwareSize() const { return fields.size; }

 private:
  XpReleaseFields fields{};
  StreamingJsonParser parser;
};
