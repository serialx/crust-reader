#pragma once

// Record the original logical operation and its dimensions at the typed service boundary.
static std::array<Slot, 5> live;
static size_t requested, decoded;
static bool deletingSeen;
extern "C" void next_loan(size_t index, size_t n) {
  requested = index;
  event("request=", index, "/", n);
}
extern "C" void refuse(int index) { refuseSlot = index; }
extern "C" void loaned(bool ok) { event("loan=", ok); }
extern "C" uint8_t* xp_web_bytes_new(size_t n) {
  // The old allocation is still live during a replacement.
  for (auto& item : live) {
    if (!item) {
      item = loan(requested, n);
      return item.get();
    }
  }
  std::abort();
}
extern "C" void xp_web_bytes_delete(uint8_t* p) {
  for (auto& item : live) {
    if (item.get() == p) {
      item.reset();
      return;
    }
  }
  std::abort();
}
extern "C" void* xp_web_crypto_new() {
  auto* owner = native_new();
  event("context=", owner != nullptr);
  return owner;
}
extern "C" void deleting() {
  if (!deletingSeen) event("delete");
  deletingSeen = true;
}
extern "C" void xp_web_crypto_delete(void* ctx) {
  deleting();
  for (auto& item : live) assert(!item);
  native_delete(ctx);
}
extern "C" void before_clear(void* ctx) {
  auto& b = cryptBuffers(ctx);
  event("clear=", b.first.size(), "/", b.second.size(), "/", b.password.size(), "/", b.encoded.size());
}
extern "C" void xp_web_crypto_clear(void* ctx) {
  native_clear(ctx);
  auto& b = cryptBuffers(ctx);
  assert(b.first.empty() && b.second.empty() && b.password.empty() && b.encoded.empty());
}
extern "C" int32_t xp_web_decode(XpWebText text, uint8_t* out, size_t n) {
  const auto length = native_decode(text, out, n);
  decoded = length < 0 ? 0 : length;
  return length;
}
static void call(int op, size_t a, size_t b, size_t len, uint8_t* out, size_t n) {
  event("call=", op, "/", a, "/", b, "/", len, "/", out != nullptr, "/", n);
}
static bool result(bool ok) {
  event("return=", ok ? 1 : -1);
  return ok;
}
extern "C" void xp_web_random(void* ctx, uint8_t* out, size_t n) {
  call(0, 0, 0, 0, out, n);
  native_random(ctx, out, n);
  result(true);
}
extern "C" void xp_web_hash(void* ctx, bool shortHash, XpWebText bytes, uint8_t* out) {
  call(shortHash ? 1 : 2, 0, 0, bytes.len, out, shortHash ? 20 : 32);
  native_hash(ctx, shortHash, bytes, out);
  result(true);
}
extern "C" int32_t xp_web_encrypt(XpWebText a, XpWebText b, uint8_t* out, size_t n) {
  call(3, a.len, b.len, decoded, out, n);
  auto code = native_encrypt(a, b, out, n);
  event("return=", code);
  return code;
}
extern "C" bool xp_web_decrypt(void* ctx, XpWebText a, XpWebText b, XpWebText bytes, uint8_t* out) {
  call(4, a.len, b.len, bytes.len, out, bytes.len);
  return result(native_decrypt(ctx, a, b, bytes, out));
}
extern "C" ptrdiff_t xp_web_private(void* ctx, XpWebText a, XpWebText bytes, uint8_t* out) {
  call(5, a.len, 0, bytes.len, out, 512);
  auto code = native_private(ctx, a, bytes, out);
  event("return=", code);
  return code;
}
extern "C" bool xp_web_generate(void* ctx) {
  call(6, 0, 0, 0, nullptr, 0);
  return result(native_generate(ctx));
}
extern "C" ptrdiff_t xp_web_public(void* ctx, XpWebText a, XpWebText bytes, uint8_t* out) {
  call(7, a.len, 0, bytes.len, out, 512);
  auto code = native_public(ctx, a, bytes, out);
  event("return=", code);
  return code;
}
extern "C" bool xp_web_sign(void* ctx, XpWebText a, XpWebText bytes, uint8_t* out) {
  call(8, a.len, 0, bytes.len, out, 128);
  return result(native_sign(ctx, a, bytes, out));
}
extern "C" bool xp_web_extract(void* ctx, XpWebText bytes) {
  call(9, 0, 0, bytes.len, nullptr, 0);
  return result(native_extract(ctx, bytes));
}
extern "C" XpWebText xp_web_crypto_output(void* ctx, uint32_t index) {
  auto bytes = native_output(ctx, index);
  event("output=", index, "/", bytes.len);
  return bytes;
}
extern "C" XpWebText xp_web_crypto_error(void* ctx) {
  auto bytes = native_error(ctx);
  event("detail=", bytes.len);
  return bytes;
}
extern "C" void xp_web_crypto_password(void* ctx, XpWebText text) {
  event("assign=", text.len);
  native_password(ctx, text);
}
extern "C" bool xp_web_crypto_encode(void* ctx, XpWebText bytes, XpWebText* output) {
  bool ok = native_encode(ctx, bytes, output);
  event("encoded=", ok, "/", output->len);
  return ok;
}
extern "C" void xp_web_crypto_oom(void*, const char* reason) {
  constexpr std::string_view reasons[] = {"input", "AES output", "random output", "RSA output", "response"};
  auto at = std::find(std::begin(reasons), std::end(reasons), reason);
  assert(at != std::end(reasons));
  event("oom=", at - std::begin(reasons));
}
