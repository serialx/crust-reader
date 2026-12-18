#include <gtest/gtest.h>
#include <xp_settings.h>

namespace {
struct Store {
  uint32_t flags;
  bool saveOk;
  int loads = 0;
  int saves = 0;
  int failures = 0;
};

TEST(StoreLoad, ReturnsCanonicalBoolAcrossRustAbi) {
  constexpr int expected[] = {0, 1, 0, 1};
  for (uint32_t flags = 0; flags < 4; ++flags) {
    for (bool saveOk : {false, true}) {
      SCOPED_TRACE(testing::Message() << "flags=" << flags << " saveOk=" << saveOk);
      Store store{flags, saveOk};
      // Observe the integer C++ receives, including any stray resave bit in the return byte.
      const int result = xp_store_load(
          &store,
          [](void* ctx) {
            auto& s = *static_cast<Store*>(ctx);
            ++s.loads;
            return s.flags;
          },
          [](void* ctx) {
            auto& s = *static_cast<Store*>(ctx);
            ++s.saves;
            return s.saveOk;
          },
          [](void* ctx) { ++static_cast<Store*>(ctx)->failures; });
      EXPECT_EQ(result, expected[flags]);
      EXPECT_EQ(store.loads, 1);
      EXPECT_EQ(store.saves, flags == 3 ? 1 : 0);
      EXPECT_EQ(store.failures, flags == 3 && !saveOk ? 1 : 0);
    }
  }
}
}  // namespace
