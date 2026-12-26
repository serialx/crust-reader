#pragma once
#include <OpdsAuthDoc.h>
#include <OpdsClient.h>
#include <OpdsImplicitAuth.h>
#include <OpdsLoginForm.h>
#include <SecureHttpClient.h>

#include <cassert>
#include <iostream>
#include <new>
#include <string_view>

// Count requested live bytes during a single call. Script and recording
// storage are prepared before measurement and never grow during the call.
static size_t live, peak, largest;
// On Apple arm64 max_align_t is smaller than the default new alignment.
struct alignas(__STDCPP_DEFAULT_NEW_ALIGNMENT__) Size {
  size_t bytes;
};
// The SDK uses nothrow new for parsers. Both forms need the same prefix
// even when a sanitizer supplies its own nothrow overload.
void* operator new(size_t n, const std::nothrow_t&) noexcept {
  if (n > SIZE_MAX - sizeof(Size)) return nullptr;
  auto* block = static_cast<Size*>(malloc(sizeof(Size) + n));
  if (!block) return nullptr;
  block->bytes = n;
  largest = std::max(largest, n);
  live += n;
  peak = std::max(peak, live);
  return block + 1;
}
void* operator new(size_t n) {
  if (auto* p = ::operator new(n, std::nothrow)) return p;
  throw std::bad_alloc();
}
void operator delete(void* p) noexcept {
  if (!p) return;
  auto* block = static_cast<Size*>(p) - 1;
  live -= block->bytes;
  free(block);
}
void operator delete(void* p, size_t) noexcept { operator delete(p); }
void operator delete(void* p, const std::nothrow_t&) noexcept { operator delete(p); }

namespace {
std::vector<freeink::Reply> script;
size_t step;
std::string trace;
void number(uint32_t n) {
  for (int i = 0; i < 4; ++i) trace.push_back(static_cast<char>(n >> (8 * i)));
}
void field(std::string_view s) {
  number(s.size());
  trace.append(s);
}
uint32_t readNumber() {
  uint32_t n = 0;
  for (int i = 0; i < 4; ++i) n |= static_cast<uint32_t>(std::cin.get()) << (8 * i);
  assert(std::cin);
  return n;
}
std::string readField() {
  std::string s(readNumber(), 0);
  std::cin.read(s.data(), s.size());
  assert(std::cin);
  return s;
}
}  // namespace

namespace freeink {
// Inert Arduino transport underneath the SDK URL helpers.
SecureClient::~SecureClient() = default;
int SecureClient::connect(IPAddress, uint16_t) { abort(); }
int SecureClient::connect(const char*, uint16_t) { abort(); }
size_t SecureClient::write(uint8_t) { abort(); }
size_t SecureClient::write(const uint8_t*, size_t) { abort(); }
int SecureClient::available() { abort(); }
int SecureClient::read() { abort(); }
int SecureClient::read(uint8_t*, size_t) { abort(); }
int SecureClient::peek() { abort(); }
void SecureClient::flush() { abort(); }
void SecureClient::stop() {}
uint8_t SecureClient::connected() { return 0; }

bool SecureHttpClient::begin(const std::string& url) {
  if (!UrlClient::begin(url)) return false;
  field(url);
  return true;
}
void SecureHttpClient::addHeader(const std::string& name, const std::string& value) {
  field(name);
  field(value);
}
int SecureHttpClient::sendRequest(const char* method, const uint8_t* body, size_t len, const DataCallback& sink) {
  field("");
  field(method);
  field({len ? reinterpret_cast<const char*>(body) : "", len});
  assert(step < script.size());
  reply = &script[step++];
  for (size_t pos = 0; pos < reply->page.size(); pos += 257) {
    assert(sink(reinterpret_cast<const uint8_t*>(reply->page.data() + pos),
                std::min<size_t>(257, reply->page.size() - pos)));
  }
  return reply->status;
}
std::string SecureHttpClient::getHeader(const std::string& name) const {
  for (const auto& h : getHeaders())
    if (h.first == name) return h.second;
  return {};
}
}  // namespace freeink
