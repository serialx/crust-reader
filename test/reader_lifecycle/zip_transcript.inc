// Compiled with the same file, logging, allocator and scratch leaves as book_zip_oracle.cpp.
#include <map>

namespace {
std::map<uint8_t*, unsigned> live;
unsigned allocations, reads, writes, refuseRead, refuseWrite;
bool shortRead;

XpAppResources observedResources() {
  auto result = resources;
  result.buffer_allocate = [](XpAppMemoryDomain domain, size_t bytes) {
    auto* ptr = resources.buffer_allocate(domain, bytes);
    ++allocations;
    printf("allocate %u %zu %d\n", allocations, bytes, ptr != nullptr);
    if (ptr) assert(live.emplace(ptr, allocations).second);
    return ptr;
  };
  result.buffer_release = [](XpAppMemoryDomain domain, uint8_t* ptr) {
    printf("release %u\n", live.at(ptr));
    live.erase(ptr);
    resources.buffer_release(domain, ptr);
  };
  return result;
}

XpEpubLeaves observedLeaves() {
  auto result = leaves;
  result.file_seek = [](void* file, uint32_t offset) {
    printf("seek %u\n", offset);
    return leaves.file_seek(file, offset);
  };
  result.file_read = [](void* file, uint8_t* data, uint32_t size) -> int32_t {
    const bool fault = ++reads == refuseRead;
    int32_t count = fault && !shortRead ? -1 : leaves.file_read(file, data, fault ? size / 2 : size);
    printf("read %u %d\n", size, count);
    return count;
  };
  result.file_close = [](void* file) {
    puts("close");
    return leaves.file_close(file);
  };
  result.scratch_claim = [](uint32_t bytes) {
    auto* ptr = leaves.scratch_claim(bytes);
    printf("claim %u %d\n", bytes, ptr != nullptr);
    return ptr;
  };
  result.scratch_release = [](const uint8_t* ptr) {
    puts("return");
    leaves.scratch_release(ptr);
  };
  result.log = [](uint8_t level, XpAppText origin, XpAppText message) {
    leaves.log(level, origin, message);
    puts(inflateEvents.back().c_str());
  };
  result.inflate_oom_log = [](XpAppText part, uint32_t size) {
    leaves.inflate_oom_log(part, size);
    puts(inflateEvents.back().c_str());
  };
  return result;
}

uint8_t partialSink(void*, const uint8_t* data, size_t length) {
  const size_t accepted = ++writes == refuseWrite ? length / 2 : length;
  printf("write %zu %zu\n", length, accepted);
  output.insert(output.end(), data, data + accepted);
  return accepted == length;
}

void extract(const std::string& path, uint8_t kind, unsigned allocation = 0, unsigned read = 0, unsigned write = 0,
             bool partial = false) {
  static const auto app = observedResources();
  static const auto io = observedLeaves();
  allocations = reads = writes = 0;
  nativeFailAfter = allocation ? allocation - 1 : SIZE_MAX;
  refuseRead = read;
  shortRead = partial;
  refuseWrite = write;
  output.clear();
  inflateEvents.clear();
  printf("run %u %u %u %u %d\n", kind, allocation, read, write, partial);
  const auto result = xp_epub_test_zip(&app, &io, text(path), text("OPS/body.xhtml"), kind, partialSink, nullptr);
  printf("result %lld %zu\n", static_cast<long long>(result), output.size());
  if (!output.empty()) fwrite(output.data(), 1, output.size(), stdout);
  puts("");
  assert(live.empty() && nativeLive == 0 && xp_test_live_allocations() == 0);
}
}  // namespace

int main(int argc, char** argv) {
  assert(argc == 2);
  for (uint8_t kind : {1, 2, 6}) {
    buildscratch::lend(block, 8);
    extract(argv[1], kind);
    const auto allocCount = allocations, readCount = reads, writeCount = writes;
    for (unsigned i = 1; i <= allocCount; ++i) {
      extract(argv[1], kind, i);
      buildscratch::reclaim();
      buildscratch::lend(block, sizeof(block));
      extract(argv[1], kind);
      buildscratch::reclaim();
      buildscratch::lend(block, 8);
    }
    for (unsigned i = 1; i <= readCount; ++i) {
      extract(argv[1], kind, 0, i);
      extract(argv[1], kind, 0, i, 0, true);
    }
    for (unsigned i = 1; i <= writeCount; ++i) extract(argv[1], kind, 0, 0, i);
    buildscratch::reclaim();
  }
}
