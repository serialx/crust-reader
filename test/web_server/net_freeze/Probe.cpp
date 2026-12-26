#include <xp_ui.h>
#include <xp_web.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <optional>
#include <string>
#include <string_view>

template <typename... Args>
static void event(Args... args) {
  std::cout << ' ';
  (std::cout << ... << args);
}

#include "Radio.h"
#include "Services.h"

// The live functions compile against the scripted services above.
#include "Native.inc"

static std::string body;
static XpWebText argument(void*, const char* key) {
  assert(std::string_view(key) == "plain");
  event("body=", body.size(), "/", fault != Fault::Missing);
  return fault == Fault::Missing ? XpWebText{} : span(body);
}

// Only classify approved, generated responses. Never print a body on mismatch.
static void response(uint16_t code, std::string_view bytes) {
  static const std::string_view errors[] = {"plugin system disabled",
                                            "missing body",
                                            "bad json",
                                            "out of memory",
                                            "unknown op",
                                            "key/iv must be 16 bytes",
                                            "data not block-aligned",
                                            "aesenc failed",
                                            "aesdec failed",
                                            "rsadec failed",
                                            "pubencrypt failed: fixture (cert 3B, data 6B)",
                                            "keygen failed: fixture",
                                            "sign failed",
                                            "pkcs12 failed: fixture",
                                            "pkcs12 failed: bundle missing, invalid, or out of memory"};
  event("reply=", code, "/", bytes.size());
  for (size_t i = 0; i < std::size(errors); ++i) {
    if (bytes == (i ? "{\"error\":\"" + std::string(errors[i]) + "\"}" : std::string(errors[i]))) {
      event("error=", i);
      return;
    }
  }
  if (bytes == R"({"public":"xxxxxxxxxxxx","private":"xxxxxxxxxxxxxxxx"})") return event("pair");
  if (bytes == R"({"key":"xxxxxxxxxxxx","cert":"xxxxxxxxxxxxxxxx"})") return event("bundle");
  constexpr std::string_view prefix = R"({"data":")";
  assert(bytes.starts_with(prefix) && bytes.ends_with("\"}"));
  const auto payload = bytes.substr(prefix.size(), bytes.size() - prefix.size() - 2);
  assert(payload.find_first_not_of('x') == std::string_view::npos);
  event("data=", payload.size());
}
static const XpWebServices files{
    .argument = argument,
    .send =
        [](void*, uint16_t code, const char* type, XpWebText bytes) {
          assert(std::string_view(type) == (code == 403 ? "text/plain" : "application/json"));
          event("send");
          response(code, {reinterpret_cast<const char*>(bytes.data), bytes.len});
        },
    .header = [](void*, const char*, XpWebText) { std::abort(); },
    .chunk = [](void*, XpWebText) { std::abort(); },
    .length = [](void*, size_t) { std::abort(); },
    .io = [](void*, uint32_t, uint32_t, const char*, uint8_t*, size_t) -> size_t { std::abort(); },
    .sensitive = [](void*, const char*) -> bool { std::abort(); },
    .book = [](void*, uint32_t, const char*, const char*) -> bool { std::abort(); },
    .buffer = [](void*, bool) -> uint8_t* { std::abort(); },
    .watchdog = [](void*) { std::abort(); },
    .yield = [](void*) { std::abort(); },
    .flags = [](void*) -> uint32_t {
      event("enabled=", fault != Fault::Disabled);
      return fault == Fault::Disabled ? 0 : 32;
    },
    .diagnostic = [](void*, uint32_t, XpWebText, XpWebText) { std::abort(); },
    .memory_error = [](void*) -> const char* { std::abort(); }};
static const XpWebRpc rpc{&files,
                          [](void*, uint16_t code, const char* text) {
                            event("rpc-send");
                            response(code, text);
                          },
                          [](void*, bool arguments) { event("release-request=", arguments); }};

static uint8_t* allocate(void* ctx, uint32_t slot, size_t n) {
  event("request=", slot, "/", n);
  uint8_t* out = xp_web_crypto_buffer(ctx, slot, n);
  assert(out == cryptBuffers(ctx).buffers[slot].get());
  event("loan=", out != nullptr);
  return out;
}
static void clear(void* ctx) {
  auto& b = cryptBuffers(ctx);
  event("clear=", b.first.size(), "/", b.second.size(), "/", b.password.size(), "/", b.encoded.size());
  xp_web_crypto_clear(ctx);
  assert(b.first.empty() && b.second.empty() && b.password.empty() && b.encoded.empty());
  for (const auto& slot : b.buffers) assert(!slot);
}
static const XpWebCrypto services{
    .request = &rpc,
    .initialize = xp_web_crypto_init,
    .allocate = allocate,
    .decode = xp_web_decode,
    .call =
        [](void* ctx, uint32_t op, XpWebText a, XpWebText b, XpWebText data, uint8_t* out, size_t n) {
          event("call=", op, "/", a.len, "/", b.len, "/", data.len, "/", out != nullptr, "/", n);
          const auto result = xp_web_crypto_call(ctx, op, a, b, data, out, n);
          event("return=", result);
          return result;
        },
    .output =
        [](void* ctx, uint32_t index) {
          auto result = xp_web_crypto_output(ctx, index);
          event("output=", index, "/", result.len);
          return result;
        },
    .last_error =
        [](void* ctx) {
          auto result = xp_web_crypto_error(ctx);
          event("detail=", result.len);
          return result;
        },
    .password =
        [](void* ctx, XpWebText text) {
          event("assign=", text.len);
          xp_web_crypto_password(ctx, text);
        },
    .encode =
        [](void* ctx, XpWebText bytes, XpWebText* output) {
          bool ok = xp_web_crypto_encode(ctx, bytes, output);
          event("encoded=", ok, "/", output->len);
          return ok;
        },
    .clear = clear,
    .oom =
        [](void*, const char* reason) {
          constexpr std::string_view reasons[] = {"input", "AES output", "random output", "RSA output", "response"};
          auto at = std::find(std::begin(reasons), std::end(reasons), reason);
          assert(at != std::end(reasons));
          event("oom=", at - std::begin(reasons));
        }};
static void* start(const char* name) {
  ordinal = 0;
  std::cout << "C " << name;
  auto ctx = xp_web_crypto_new();
  event("context=", ctx != nullptr);
  return ctx;
}
static void finish(void* ctx) {
  event("delete");
  xp_web_crypto_delete(ctx);
  std::cout << " done\n";
}
static void request(const char* name, std::string json, Fault problem = Fault::None, int refused = -1) {
  body = std::move(json);
  fault = problem;
  refuseSlot = refused;
  if (auto ctx = start(name)) {
    xp_web_crypto(ctx, &services);
    finish(ctx);
  } else {
    std::cout << " unavailable\n";
  }
}

static void ownerCases() {
  refuseContext = true;
  request("refused", "{}");
  refuseContext = false;
  auto ctx = start("replace");
  for (uint32_t i = 0; i < 4; ++i) allocate(ctx, i, 11 + i);
  allocate(ctx, 2, 31);
  refuseSlot = 1;
  allocate(ctx, 1, 19);
  assert(!cryptBuffers(ctx).buffers[1]);
  refuseSlot = -1;
  allocate(ctx, 1, 0);
  clear(ctx);
  finish(ctx);

  request("disabled", "{}", Fault::Disabled);
  request("missing", "", Fault::Missing);
  request("malformed", "{");
  request("unknown", "{}");
  request("empty", R"({"op":"random","len":0})");
  request("null-empty", R"({"op":"random","len":-1})", Fault::None, 3);
  request("limit", R"({"op":"random","len":4097})");
  request("random-oom", R"({"op":"random"})", Fault::None, 3);
  request("empty-encode", R"({"op":"random"})", Fault::EncodeEmpty);
  request("sentinel", R"({"op":"random"})", Fault::EncodeSentinel);
  request("hash", R"({"op":"sha1","data":"AAAA"})");
  request("decode-error", R"({"op":"sha256","data":"AAAA"})", Fault::Decode);
  for (size_t n : {65535, 65536, 65537}) {
    request("boundary", R"({"op":"sha256","data":")" + std::string(n, 'A') + "\"}");
  }
  // Scripted lengths only. No private fixtures, RNG, or real primitive calls.
  auto block = [](std::string op, size_t n) {
    const auto field = std::string(22, 'A') + "==";
    return "{\"op\":\"" + op + "\",\"key\":\"" + field + "\",\"iv\":\"" + field + "\",\"data\":\"" +
           std::string(n, 'A') + "\"}";
  };
  auto full = block("aesenc", 24);
  request("full", full);
  for (int i = 0; i != 4; ++i) request("refuse-slot", full, Fault::None, i);
  request("refuse-aes", full, Fault::AesAllocation);
  request("bad-length", R"({"op":"aesenc"})");
  request("encrypt-error", full, Fault::Service);
  request("decrypt", block("aesdec", 24));
  request("decrypt-error", block("aesdec", 24), Fault::Service);
  request("decrypt-null", block("aesdec", 0), Fault::None, 3);
  request("unaligned", block("aesdec", 4));
  for (auto error : {Fault::None, Fault::Service}) {
    request("private", R"({"op":"rsadec","private":"AAAA","data":"AAAAAAAA"})", error);
    request("public", R"({"op":"pubencrypt","cert":"AAAA","data":"AAAAAAAA"})", error);
    request("generate", R"({"op":"keygen"})", error);
    request("sign", R"({"op":"sign","private":"AAAA","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAA"})", error);
    request("bundle", R"({"op":"pkcs12","data":"AAAA","password":"fixture"})", error);
  }
  request("rsa-oom", R"({"op":"rsadec","private":"AAAA","data":"AAAAAAAA"})", Fault::None, 3);
  request("bundle-empty", R"({"op":"pkcs12"})");
}

static void radioCases() {
  for (bool fail : {false, true}) {
    refuseMac = fail;
    for (bool protectedNetwork : {false, true}) {
      std::cout << "N join " << fail << "/" << protectedNetwork;
      joinStation("fixture", "", protectedNetwork);
      auto normal = status();
      auto oracle = oracleStatus();
      event("result=", normal, "/", oracle);
      std::cout << '\n';
    }
  }
  constexpr IPAddress examples[] = {
      {0, 0, 0, 0}, {255, 255, 255, 255}, {0, 9, 10, 99}, {100, 127, 128, 255}, {192, 0, 2, 1}};
  for (size_t i = 0; i < std::size(examples); ++i) {
    WiFi.station = examples[i];
    WiFi.ap = examples[(i + 1) % std::size(examples)];
    for (const char* method : {"station", "ap", "picker"}) {
      std::cout << "N " << method << " " << i;
      std::array<uint8_t, 16> bytes;
      bytes.fill(0xab);
      if (std::string_view(method) == "picker") {
        pickerIp(reinterpret_cast<char*>(bytes.data()));
      } else {
        const auto length = xp_web_ip(std::string_view(method) == "ap", bytes.data());
        event("length=", length);
      }
      event("bytes=");
      for (auto byte : bytes) std::printf("%02x", unsigned(byte));
      std::cout << '\n';
    }
  }
}

static uint8_t action;
extern "C" uint8_t home_action() { return action; }
extern "C" bool held(uint8_t button) {
  assert(button == 0);
  return mappedInputManager.isPressed(MappedInputManager::Button::Back);
}
extern "C" bool edge(uint8_t button, uint8_t kind, uint8_t home) {
  assert(button == 0 && kind == 0);
  return mappedInputManager.wasPressed(MappedInputManager::Button::Back, static_cast<HomeButtonAction>(home));
}
extern "C" bool sample(XpUiInput* input);
static void inputCases() {
  for (action = 0; action < int(HomeButtonAction::Count); ++action) {
    for (int mask = 0; mask < 8; ++mask) {
      mappedInputManager.mask = mask;
      for (uint32_t seed : {0u, 2u}) {
        std::cout << "I " << int(action) << "/" << mask << "/" << seed;
        XpUiInput input{seed, 8, seed, 9, 10, -4, 3, 2, 1, 5, 6, -7};
        auto expected = input;
        const bool home = sample(&input);
        expected.held = input.held;
        expected.pressed = input.pressed;
        assert(std::memcmp(&input, &expected, sizeof(input)) == 0);
        event("result=", input.held, ",", input.pressed, ",", home);
        std::cout << '\n';
      }
    }
  }
}
int main() {
  ownerCases();
  radioCases();
  inputCases();
}
