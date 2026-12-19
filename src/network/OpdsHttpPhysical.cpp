#include "OpdsHttpPhysical.h"

#include "network/HttpTransfer.h"

#include <memory>
#include <new>
#include <vector>

namespace {
using httptransfer::ClientStorage;
using Headers = std::vector<std::pair<std::string, std::string>>;
struct Storage : ClientStorage {
  std::string answer;
  Headers headers;
};
static_assert(alignof(Storage) <= alignof(uintptr_t));
static_assert(sizeof(Storage) <= 124 * sizeof(uintptr_t));

Storage& storage(void* client) { return *static_cast<Storage*>(static_cast<ClientStorage*>(client)); }

void* init(void* block, size_t bytes, const XpHttpLeaves** leaves) {
  if (!block || bytes < sizeof(Storage) || reinterpret_cast<uintptr_t>(block) % alignof(Storage)) return nullptr;
  *leaves = &httptransfer::leaves();
  return static_cast<ClientStorage*>(new (block) Storage);
}

void destroy(void* client) { std::destroy_at(&storage(client)); }

XpHttpBytes challenge(void* client, bool arm) {
  auto& s = storage(client);
  if (arm) s.answer.clear();
  s.challenge = arm ? &s.answer : nullptr;
  return httptransfer::nativeText(s.answer).bytes;
}

bool at(void* client, size_t index, XpHttpBytes* name, XpHttpBytes* value) {
  auto& s = storage(client);
  if (index == 0) {
    // The SDK exposes duplicate headers only by copying the whole vector.
    auto& http = *std::launder(reinterpret_cast<freeink::SecureHttpClient*>(s.bytes));
    s.headers = http.getHeaders();
  }
  if (index >= s.headers.size()) return false;
  const auto& entry = s.headers[index];
  *name = httptransfer::nativeText(entry.first).bytes;
  *value = httptransfer::nativeText(entry.second).bytes;
  return true;
}

void close(void* client) { Headers{}.swap(storage(client).headers); }
}  // namespace

const XpOpdsHttp XP_OPDS_HTTP{init, destroy, challenge, at, close};
