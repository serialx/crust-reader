#include <MinizConfig.h>
#include <gtest/gtest.h>

#include <array>
#include <fstream>
#include <iterator>
#include <vector>

#define mz_inflateInit2 oldInit2
#define mz_inflateInit oldInit
#define mz_inflate_ex oldStep
#define mz_inflate oldInflate
#define mz_inflateEnd oldEnd
extern "C" int oldStep(mz_streamp, int, int);
#include "legacy/MinizCompat.cpp"
#undef mz_inflateInit2
#undef mz_inflateInit
#undef mz_inflate_ex
#undef mz_inflate
#undef mz_inflateEnd

namespace {
using Bytes = std::vector<uint8_t>;
struct Trace {
  int result;
  unsigned in, out;
  mz_ulong consumed, written, checksum;
  std::array<uint8_t, 257> bytes;
  bool operator==(const Trace&) const = default;
};

size_t requested;
void* track(void*, size_t items, size_t size) {
  requested = items * size;
  return malloc(requested);
}

void compare(const Bytes& input, int bits, void (*inject)(Trace&) = nullptr) {
  mz_stream ref{}, now{};
  ref.zalloc = now.zalloc = track;
  ASSERT_EQ(oldInit2(&ref, bits), MZ_OK);
  const size_t limit = requested;
  ASSERT_EQ(mz_inflateInit2(&now, bits), MZ_OK);
  EXPECT_LE(requested, limit);
  size_t offset = 0;
  for (unsigned call = 0; call < 200000; ++call) {
    auto step = [&](mz_stream& stream, auto inflate) {
      Trace t{};
      if (!stream.avail_in && offset < input.size()) {
        stream.avail_in = std::min<size_t>(1 + call % 113, input.size() - offset);
        stream.next_in = input.data() + offset;
      }
      stream.avail_out = call % 17 == 0 ? 0 : t.bytes.size();
      stream.next_out = stream.avail_out ? t.bytes.data() : nullptr;
      t.result = inflate(&stream, MZ_NO_FLUSH);
      t.in = stream.avail_in;
      t.out = stream.avail_out;
      t.consumed = stream.total_in;
      t.written = stream.total_out;
      t.checksum = stream.adler;
      return t;
    };
    auto expected = step(ref, oldInflate);
    auto actual = step(now, mz_inflate);
    if (inject && actual.written) {
      inject(actual);
      EXPECT_NE(actual, expected);
      inject = nullptr;
      break;
    }
    ASSERT_EQ(actual, expected);
    EXPECT_EQ(ref.next_in, now.next_in);
    offset = ref.total_in + ref.avail_in;
    if (expected.result != MZ_OK) {
      if (expected.result == MZ_DATA_ERROR) EXPECT_EQ(step(ref, oldInflate), step(now, mz_inflate));
      break;
    }
    ASSERT_LT(call, 199999u);
  }
  EXPECT_EQ(inject, nullptr);
  EXPECT_EQ(oldEnd(&ref), mz_inflateEnd(&now));
}

TEST(MinizCompat, FrozenStreams) {
  for (auto name : {"stored", "fixed", "dynamic", "empty"}) {
    for (int bits : {-15, 15}) {
      std::ifstream file(std::string(INFLATE_FIXTURES) + "/" + name + (bits > 0 ? ".zlib" : ".raw"), std::ios::binary);
      Bytes input(std::istreambuf_iterator<char>(file), {});
      ASSERT_FALSE(input.empty());
      compare(input, bits);
      input.back() ^= 0x80;
      compare(input, bits);
      input.pop_back();
      compare(input, bits);
    }
  }
  for (unsigned n = 0; n < 256; ++n) {
    Bytes input{1, uint8_t(n), 0, uint8_t(~n), 255};
    for (unsigned k = 0; k < n; ++k) input.push_back(uint8_t(k * n));
    compare(input, -15);
    input[n % input.size()] ^= uint8_t(1u << (n % 8));
    compare(input, -15);
  }
}

TEST(MinizCompat, DetectsByteStatusAndChecksumFaults) {
  const Bytes one{1, 1, 0, 254, 255, 42};
  compare(one, -15, [](Trace& t) { t.bytes[0] ^= 1; });
  compare(one, -15, [](Trace& t) { t.result = MZ_BUF_ERROR; });
  compare(one, -15, [](Trace& t) { ++t.checksum; });
}
}  // namespace
