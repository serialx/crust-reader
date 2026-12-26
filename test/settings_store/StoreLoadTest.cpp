#include <HalStorage.h>
#include <ObfuscationUtils.h>
#include <PersistableStore.h>
#include <gtest/gtest.h>

#include <cstdlib>

// The linked native store also supplies password extraction. This fixture
// never requests it. The separate store oracle links the real codec.
std::string obfuscation::deobfuscateFromBase64(const char*, size_t, bool*, bool*) { std::abort(); }

namespace {
struct Store : PersistableStore<Store> {
  uint32_t flags;
  int loads = 0;
  mutable int saves = 0;

  static const char* getFilePath() { return "/.crosspoint/state.json"; }
  bool fromJson(const XpStoreJsonOps&) {
    ++loads;
    if (flags & 2) requestResave();
    return flags & 1;
  }
  void toJson(const XpStoreJsonOps&) const { ++saves; }
};

TEST(StoreLoad, ReturnsCanonicalBoolAcrossRustAbi) {
  constexpr int expected[] = {0, 1, 0, 1};
  for (uint32_t flags = 0; flags < 4; ++flags) {
    for (bool saveOk : {false, true}) {
      SCOPED_TRACE(testing::Message() << "flags=" << flags << " saveOk=" << saveOk);
      Store store;
      store.flags = flags;
      store_test::files[Store::getFilePath()] = "{}";
      store_test::failWrite = !saveOk;
      store_test::logs.clear();
      // Test the same native adapter and end-of-loan ABI as the six boot stores.
      const int result = store.loadFromFile();
      EXPECT_EQ(result, expected[flags]);
      EXPECT_EQ(store.loads, 1);
      EXPECT_EQ(store.saves, flags == 3 ? 1 : 0);
      const bool failed = flags == 3 && !saveOk;
      ASSERT_EQ(store_test::logs.size(), failed ? 2u : 0u);
      if (failed) EXPECT_NE(store_test::logs.back().find("Failed to resave"), std::string::npos);
    }
  }
}
}  // namespace
