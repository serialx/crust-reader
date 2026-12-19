#include "OpdsHttpPhysical.h"

#include <HalStorage.h>

#include <memory>
#include <new>
#include <vector>

#include "network/HttpTransfer.h"

namespace {
using httptransfer::ClientStorage;
using Headers = std::vector<std::pair<std::string, std::string>>;
struct Loan : ClientStorage {
  std::string answer;
  Headers headers;
  HalFile file;
};
static_assert(alignof(Loan) <= alignof(uintptr_t));
static_assert(sizeof(Loan) <= 128 * sizeof(uintptr_t));

Loan& storage(void* client) { return *static_cast<Loan*>(static_cast<ClientStorage*>(client)); }

void* init(void* block, size_t bytes, const XpHttpLeaves** leaves) {
  if (!block || bytes < sizeof(Loan) || reinterpret_cast<uintptr_t>(block) % alignof(Loan)) return nullptr;
  *leaves = &httptransfer::leaves();
  return static_cast<ClientStorage*>(new (block) Loan);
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

void* file(void* client) { return &storage(client).file; }
}  // namespace

const XpOpdsHttp XP_OPDS_HTTP{init, destroy, challenge, at, close, file};
