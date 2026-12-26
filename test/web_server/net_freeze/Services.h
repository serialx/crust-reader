#pragma once
#include "lib/Memory/Memory.h"

// Each successful loan gets an ordinal, including a successful zero-byte loan.
uint8_t* native_bytes_new(size_t n);
void native_bytes_delete(uint8_t* p);
struct Release {
  uint32_t slot;
  size_t size;
  unsigned id;
  void operator()(uint8_t* bytes) const {
    event("release=", slot, "/", size, "#", id);
    native_bytes_delete(bytes);
  }
};
using Slot = std::unique_ptr<uint8_t[], Release>;
static int refuseSlot = -1;
static unsigned ordinal;
static Slot loan(uint32_t slot, size_t size) {
  auto data = int(slot) == refuseSlot ? nullptr : native_bytes_new(size);
  const unsigned id = data ? ++ordinal : 0;
  event("allocate=", slot, "/", size, "#", id);
  return Slot(data, Release{slot, size, id});
}

enum class Fault { None, Service, AesAllocation, EncodeEmpty, EncodeSentinel, Decode, Disabled, Missing };
static Fault fault;
static bool refuseContext;

// SDK doubles never perform cryptography. Only lengths and statuses enter the trace.
struct String : std::string {
  using std::string::string;
  bool isEmpty() const { return empty(); }
  String& operator=(const char* value) {
    assign(value ? value : "");
    return *this;
  }
};
namespace base64 {
static String encode(const uint8_t*, size_t n) {
  event("sdk-encode=", n);
  if (fault == Fault::EncodeSentinel) return "-FAIL-";
  if (fault == Fault::EncodeEmpty) return {};
  return String(4 * ((n + 2) / 3), 'x');
}
}  // namespace base64
namespace freeink::content {
static int base64Decode(const char*, size_t n, uint8_t* out, size_t capacity) {
  // Fields with 24 characters model a padded 16-byte input.
  int size = n == 24 ? 16 : int(n * 3 / 4);
  if (fault == Fault::Decode) size = -1;
  assert(size < 0 || size_t(size) <= capacity);
  if (size > 0) std::fill_n(out, size, 0);
  event("decode=", n, "/", capacity, "->", size);
  return size;
}
using Bytes = std::vector<uint8_t>;
struct RsaKeyPairDer {
  Bytes spki, pkcs8;
};
struct WolfsslCrypto {
  std::string lastError = "fixture";
  WolfsslCrypto() { event("init"); }
  ~WolfsslCrypto() { event("drop-sdk"); }
  void randomBytes(uint8_t*, size_t n) { event("random=", n); }
  void sha1(const uint8_t*, size_t n, uint8_t*) { event("sha1=", n); }
  void sha256(const uint8_t*, size_t n, uint8_t*) { event("sha256=", n); }
  bool aes128CbcDecrypt(const uint8_t*, const uint8_t*, const uint8_t*, size_t n, uint8_t*) {
    event("decrypt=", n);
    return fault != Fault::Service;
  }
  int rsaPrivateRaw(const uint8_t*, size_t a, const uint8_t*, size_t n, uint8_t*, size_t cap) {
    event("private=", a, "/", n, "/", cap);
    return fault == Fault::Service ? -1 : 9;
  }
  bool rsaGenerate(RsaKeyPairDer* out) {
    event("generate");
    out->spki.resize(8);
    out->pkcs8.resize(11);
    return fault != Fault::Service;
  }
  bool rsaPublicEncrypt(const uint8_t*, size_t a, const uint8_t*, size_t n, uint8_t*, size_t cap, size_t* size) {
    event("public=", a, "/", n, "/", cap);
    *size = 13;
    return fault != Fault::Service;
  }
  bool rsaPrivateSignRaw(const uint8_t*, size_t a, const uint8_t*, uint8_t*) {
    event("sign=", a);
    return fault != Fault::Service;
  }
  bool pkcs12Extract(const uint8_t*, size_t n, const std::string& password, Bytes* first, Bytes* second) {
    event("extract=", n, "/", password.size());
    first->resize(7);
    second->resize(12);
    return fault != Fault::Service;
  }
};
}  // namespace freeink::content
struct Aes {
  Aes() { event("aes-init"); }
  ~Aes() { event("aes-drop"); }
};
static std::unique_ptr<Aes> aesContext() {
  event("aes-allocate=", fault != Fault::AesAllocation);
  return fault == Fault::AesAllocation ? nullptr : makeUniqueNoThrow<Aes>();
}
enum { AES_ENCRYPTION = 1 };
static int wc_AesSetKey(Aes*, const uint8_t*, size_t n, const uint8_t*, int mode) {
  event("set=", n, "/", mode);
  return fault == Fault::Service ? -1 : 0;
}
static int wc_AesCbcEncrypt(Aes*, uint8_t* out, const uint8_t* in, size_t n) {
  event("encrypt=", n, "/", out == in);
  return 0;
}
