#include <BookKey.h>
#include <DeviceSecret.h>
#include <HalStorage.h>
#include <LcpLicense.h>
#include <Logging.h>
#include <Memory.h>
#include <ProtectedBook.h>
#include <WolfsslCrypto.h>
#include <wolfssl/wolfcrypt/aes.h>
#include <wolfssl/wolfcrypt/hash.h>

#include <fstream>
#include <stdexcept>

#include "../web_wire/legacy/WebCrypto.h"

struct Bridge {
  std::unique_ptr<freeink::content::WolfsslCrypto> crypto = std::make_unique<freeink::content::WolfsslCrypto>();
  std::vector<uint8_t> first, second;
  std::string password;
};
static Bridge& crypt(void* p) { return *static_cast<Bridge*>(p); }

#include "Leaves.inc"

namespace {
using Bytes = std::vector<uint8_t>;
Bytes input(const std::string& path) {
  std::ifstream file(path, std::ios::binary);
  if (!file) throw std::runtime_error(path);
  return {std::istreambuf_iterator<char>(file), {}};
}
class Book final : public freeink::content::ByteSource {
  Bytes bytes;

 public:
  explicit Book(const std::string& path) : bytes(input(path)) {}
  uint64_t size() const override { return bytes.size(); }
  int32_t readAt(uint64_t pos, void* out, uint32_t len) override {
    if (pos >= size()) return 0;
    size_t n = std::min<size_t>(len, size() - pos);
    memcpy(out, bytes.data() + pos, n);
    return n;
  }
};
void output(const std::string& path, const Bytes& data) {
  std::ofstream file(path, std::ios::binary);
  if (!file.write(reinterpret_cast<const char*>(data.data()), data.size())) throw std::runtime_error(path);
}
XpWebText view(const Bytes& b) { return {b.data(), b.size()}; }
void require(bool ok, const char* op) {
  if (!ok) throw std::runtime_error(op);
}
}  // namespace

int cryptoProbe() {
  Bridge bridge;
  auto& backend = *bridge.crypto;
  const Bytes key = input("key"), iv = input("iv"), message = input("message");
  Bytes out(512);
  const auto call = [&](XpWebCryptoOp op, const Bytes& a, const Bytes& b, const Bytes& data) {
    return webCrypto(&bridge, op, view(a), view(b), view(data), out.data(), out.size());
  };
  for (auto op : {XP_WEB_SHA1, XP_WEB_SHA256, XP_WEB_RANDOM}) {
    out.assign(op == XP_WEB_SHA1 ? 20 : 32, 0);
    require(call(op, {}, {}, message) == 1, "hash/random");
    output(op == XP_WEB_SHA1 ? "sha1" : op == XP_WEB_SHA256 ? "sha256" : "random", out);
  }
  require(pluginHash(nullptr, view(message), out.data()), "plugin hash");
  output("plugin", out);
  out = input("padded");
  require(call(XP_WEB_AES_ENCRYPT, key, iv, message) == 1, "aesenc");
  output("aesenc", out);
  require(call(XP_WEB_AES_DECRYPT, key, iv, input("cbc128")) == 1, "aesdec");
  output("aesdec", out);
  require(backend.aes128CbcEncrypt(key.data(), iv.data(), message.data(), message.size(), out.data()), "padded AES");
  output("sdkenc", out);
  auto chapter = input("chapter");
  out.resize(chapter.size() - 16);
  require(backend.aes128CbcDecrypt(key.data(), chapter.data(), chapter.data() + 16, out.size(), out.data()), "chapter");
  output("plain", out);
  auto cbc = input("cbc256");
  out.resize(cbc.size());
  require(backend.aes256CbcDecrypt(key.data(), iv.data(), cbc.data(), cbc.size(), out.data()), "aes256");
  output("aes256", out);

  for (size_t n : {16, 32}) {
    Book source(n == 16 ? "protected.epub" : "aes256.epub");
    freeink::content::ProtectedBook book;
    require(book.open(source) && book.isProtected(), "open protected book");
    book.setContentKey(key.data(), n);
    Bytes decoded;
    require(book.decryptEntryToSink(
                source, backend, "OPS/chapter.xhtml",
                [](void* ctx, const uint8_t* p, size_t size) {
                  auto& dest = *static_cast<Bytes*>(ctx);
                  dest.insert(dest.end(), p, p + size);
                  return true;
                },
                &decoded),
            "decrypt protected chapter");
    output("chapter" + std::to_string(n * 8), decoded);
  }

  freeink::content::LcpLicense license;
  auto json = input("license");
  require(parseLcpLicense(reinterpret_cast<const char*>(json.data()), json.size(), &license), "parse license");
  Bytes user(32), content(32);
  lcpUserKey(backend, "fixture", 7, user.data());
  require(lcpCheckUserKey(backend, license, user.data()), "LCP check");
  require(lcpContentKey(backend, license, user.data(), content.data()), "LCP key");
  output("basic", content);
  user[0] ^= 1;
  require(!lcpCheckUserKey(backend, license, user.data()), "LCP accepted wrong key");

  Bytes priv(32), pub(32), shared(32), kek(32), plain(32);
  require(backend.x25519MakeKey(priv.data(), pub.data()), "X25519 generation");
  output("priv", priv);
  output("pub", pub);
  require(backend.x25519SharedSecret(input("alice").data(), input("bob").data(), shared.data()), "X25519");
  output("shared", shared);
  const auto info = input("info");
  require(backend.hkdfSha256(shared.data(), 32, info.data(), info.size(), kek.data(), 32), "HKDF");
  output("derived", kek);
  auto gcm = input("wrapped");
  const auto decrypt = [&] {
    return backend.aes256GcmDecrypt(kek.data(), iv.data(), gcm.data(), 32, gcm.data() + 32, plain.data());
  };
  require(decrypt(), "GCM");
  output("unwrapped", plain);
  require(lcpUnwrapContentKey(backend, input("alice").data(), input("bob").data(), iv.data(), gcm.data(),
                              gcm.data() + 32, plain.data()),
          "LCP unwrap");
  output("unlock", plain);
  gcm.back() ^= 1;
  require(!decrypt(), "GCM accepted wrong tag");

  for (const auto [legacyFile, n] : {std::pair{true, 16u}, {false, 16u}, {false, 32u}}) {
    auto& record = files["book.key"];
    if (legacyFile) {
      auto legacy = input("legacy");
      record.assign(legacy.begin(), legacy.end());
    } else {
      require(bookkey::write("book", key.data(), n, 12345), "book write");
      output("v2-" + std::to_string(n), Bytes(record.begin(), record.end()));
    }
    uint8_t decoded[32]{};
    int64_t expires = 0;
    require(bookkey::read("book", decoded, &expires) == n && expires == 12345 && !memcmp(decoded, key.data(), n),
            "book read");
    record[7] ^= 1;
    require(!bookkey::read("book", decoded, &expires), "book accepted modified expiry");
  }

  require(call(XP_WEB_RSA_GENERATE, {}, {}, {}) == 1, "keygen");
  output("spki", bridge.first);
  output("pkcs8", bridge.second);
  const auto signing = input("signing");
  out.resize(512);
  require(call(XP_WEB_RSA_PRIVATE, signing, {}, input("raw")) == 128, "private RSA");
  output("private", Bytes(out.begin(), out.begin() + 128));
  require(call(XP_WEB_RSA_SIGN, signing, {}, input("digest")) == 1, "sign");
  output("signature", Bytes(out.begin(), out.begin() + 128));
  require(call(XP_WEB_RSA_PUBLIC, input("cert4096"), {}, message) == 512, "public RSA");
  output("cipher", out);
  auto bundle = input("bundle");
  bridge.password = "public";
  require(call(XP_WEB_PKCS12, {}, {}, bundle) == 1, "PKCS12");
  output("extracted", bridge.first);
  output("cert", bridge.second);
  bridge.password = "wrong";
  require(call(XP_WEB_PKCS12, {}, {}, bundle) < 0, "PKCS12 accepted wrong password");
  return 0;
}
