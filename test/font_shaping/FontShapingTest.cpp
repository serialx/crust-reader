#include <Arduino.h>
#include <HalStorage.h>
#include <Logging.h>
#include <VectorFontSupport.h>
#include <gtest/gtest.h>
#include <xp_vector_physical.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <vector>

#include "ComplexShaper.h"
#include "Fnv1a.h"

// Mirrors Source in FontShaping.cpp and font_registry.rs.
struct Source {
  const char* path;
  uint32_t style;
#if CROSSPOINT_VECTOR_FONTS
  uint32_t scale;
  XpFtSource vector;
#endif
};
extern "C" {
const char* xp_native_shape(void* storage, Source* source, const char* bytes, size_t length, size_t* size);
void xp_native_shape_drop(void* storage);
void xp_native_shape_scope(bool begin);
void xp_native_shape_release();
}

// NOR flash: an erase sets bits, a write only clears them.
namespace flash {
constexpr uint32_t kSize = FAKE_FLASH_SIZE;
std::vector<uint8_t> bytes(kSize, 0xFF);
int erases = 0;
int writes = 0;
bool failWrites = false;
uint32_t nextHandle = 1;
std::map<uint32_t, uint32_t> maps;
}  // namespace flash

#ifdef FLASH_BLOB_CACHE_EXTERNAL_BACKEND
namespace FlashBlobCache::backend {
bool open(uint32_t* size) {
  *size = flash::kSize;
  return true;
}
bool read(const uint32_t offset, void* out, const uint32_t length) {
  std::memcpy(out, flash::bytes.data() + offset, length);
  return true;
}
bool erase(const uint32_t offset, const uint32_t length) {
  std::fill_n(flash::bytes.begin() + offset, length, 0xFF);
  flash::erases++;
  return true;
}
bool write(const uint32_t offset, const void* in, const uint32_t length) {
  flash::writes++;
  if (flash::failWrites) return false;
  for (uint32_t i = 0; i < length; i++) flash::bytes[offset + i] &= static_cast<const uint8_t*>(in)[i];
  return true;
}
const uint8_t* map(const uint32_t offset, uint32_t, uint32_t* handle) {
  *handle = flash::nextHandle++;
  flash::maps[*handle] = offset;
  return flash::bytes.data() + offset;
}
void unmap(const uint32_t handle) { EXPECT_EQ(flash::maps.erase(handle), 1u); }
}  // namespace FlashBlobCache::backend
#endif

namespace {

constexpr uint32_t kPpem = 2133;
constexpr char kBengali[] = "\xE0\xA6\x95\xE0\xA7\x8D\xE0\xA6\xB7";     // ka + virama + ssa
[[maybe_unused]] constexpr char kTamil[] = "\xE0\xAE\x95\xE0\xAF\x8A";  // ka + vowel sign o

std::vector<uint8_t> layout(const char* file) {
  std::vector<uint8_t> bytes;
  if (FILE* f = std::fopen((std::string(SHAPING_FIXTURE_DIR) + "/" + file).c_str(), "rb")) {
    int c;
    while ((c = std::fgetc(f)) != EOF) bytes.push_back(static_cast<uint8_t>(c));
    std::fclose(f);
  }
  return bytes;
}
const std::vector<uint8_t>& bengali() {
  static const auto bytes = layout("NotoSansBengali-Regular.layout");
  return bytes;
}
[[maybe_unused]] const std::vector<uint8_t>& tamil() {
  static const auto bytes = layout("NotoSansTamil-Regular.layout");
  return bytes;
}

// A one-style .cpfont that holds only what the loader reads. `salt` changes
// the content of an unused tail, so each salt is a different table.
void addFont(const char* path, std::vector<uint8_t> table, const uint8_t salt = 0) {
  if (salt != 0) table.insert(table.end(), 4, salt);
  std::vector<uint8_t> file(64);
  const auto put = [&](const size_t at, const uint32_t value) { std::memcpy(file.data() + at, &value, 4); };
  std::memcpy(file.data(), "CPFONT\0\0", 8);
  file[8] = 4;
  file[12] = 1;
  put(32 + 28, 64);
  file.resize(84);
  std::memcpy(file.data() + 64, "CPSH\x02\x00", 6);
  put(72, kPpem);
  put(76, static_cast<uint32_t>(table.size()));
  put(80, fnv1a::hash(table.data(), table.size()));
  file.insert(file.end(), table.begin(), table.end());
  card::files[path] = std::move(file);
}

std::string shape(const char* path, const char* text) {
  Source source{};
  source.path = path;
  alignas(std::string) unsigned char storage[8 * sizeof(uintptr_t)];
  size_t size = 0;
  const char* shaped = xp_native_shape(storage, &source, text, std::strlen(text), &size);
  std::string out(shaped, size);
  xp_native_shape_drop(storage);
  EXPECT_EQ(card::open, 0) << "a font file stayed open";
  return out;
}

bool loadHeap(void* ctx, ComplexShaper::Blob* out) {
  const auto& table = *static_cast<const std::vector<uint8_t>*>(ctx);
  auto* data = static_cast<uint8_t*>(ComplexShaper::allocate(table.size()));
  if (data == nullptr) return false;
  std::memcpy(data, table.data(), table.size());
  *out = {data, static_cast<uint32_t>(table.size()), nullptr};
  return true;
}

// The same text shaped with the whole table in memory.
std::string reference(const std::vector<uint8_t>& table, const char* text) {
  const size_t budget = ComplexShaper::memoryStats().budget;
  ComplexShaper::setMemoryBudget(1024 * 1024);
  std::string out;
  {
    ComplexShaper shaper;
    shaper.setBlobSource(loadHeap, const_cast<std::vector<uint8_t>*>(&table), 7);
    shaper.setScale(kPpem);
    EXPECT_TRUE(shaper.shape(text, out));
  }
  ComplexShaper::setMemoryBudget(budget);
  return out;
}

int count(const char* part) {
  return static_cast<int>(std::count_if(logLines.begin(), logLines.end(),
                                        [&](const auto& line) { return line.find(part) != std::string::npos; }));
}
[[maybe_unused]] constexpr uint32_t kSlot = 128 * 1024;
[[maybe_unused]] constexpr char kCopy[] = "[FBC] Copying ";
[[maybe_unused]] constexpr char kReady[] = "[SHAPE] Face ready";
[[maybe_unused]] constexpr char kRefused[] = "fits neither the heap nor a flash cache here";

class FontShapingTest : public testing::Test {
 protected:
  uint32_t firstHandle = 0;
  void SetUp() override {
    card::files.clear();
    card::opens = 0;
    card::failReadsAfter = SIZE_MAX;
    std::fill(flash::bytes.begin(), flash::bytes.end(), 0xFF);
    flash::erases = flash::writes = 0;
    flash::failWrites = false;
    firstHandle = flash::nextHandle;
    logLines.clear();
  }
  void TearDown() override {
    ESP.freeHeap = UINT32_MAX;
    xp_native_shape_release();
    EXPECT_TRUE(flash::maps.empty()) << "a slot stayed mapped";
    EXPECT_EQ(ComplexShaper::memoryStats().current, 0u);
  }
};

#if defined(BOARD_HAS_PSRAM)

TEST_F(FontShapingTest, KeepsEveryTableInMemoryWithPsram) {
  addFont("/b", bengali());
  EXPECT_EQ(shape("/b", kBengali), reference(bengali(), kBengali));
  EXPECT_EQ(flash::erases + flash::writes, 0);
  EXPECT_EQ(count("[FBC]"), 0);
}

#elif FAKE_FLASH_SIZE < 0x60000

TEST_F(FontShapingTest, RefusesALargeTableWithoutAPartitionAndSaysSoOnce) {
  addFont("/b", bengali(), 1);
  const std::string plain = shape("/b", kBengali);
  EXPECT_NE(plain, reference(bengali(), kBengali));
  EXPECT_EQ(shape("/b", kBengali), plain);
  EXPECT_EQ(count(kRefused), 1);
  EXPECT_EQ(flash::erases + flash::writes, 0);
}

TEST_F(FontShapingTest, ShapesASmallTableFromTheHeapWithoutAPartition) {
  addFont("/t", tamil());
  EXPECT_EQ(shape("/t", kTamil), reference(tamil(), kTamil));
  EXPECT_EQ(flash::erases + flash::writes, 0);
}

#else

TEST_F(FontShapingTest, CopiesATableOnceAndReusesTheSlot) {
  addFont("/b", bengali());
  const std::string expected = reference(bengali(), kBengali);
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_EQ(count(kCopy), 1);
  EXPECT_EQ(flash::erases, 2);  // slot, directory
  const int writes = flash::writes;
  // After a release, as after a restart, the slot is mapped again.
  xp_native_shape_release();
  EXPECT_TRUE(flash::maps.empty());
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_EQ(count(kCopy), 1);
  EXPECT_EQ(flash::erases, 2);
  EXPECT_EQ(flash::writes, writes);
}

// The guard for lists: rows are texts outside a scope, in two styles and two
// sizes of a family. Only the first text of a table may prepare it.
TEST_F(FontShapingTest, ListDrawsPrepareEachTableOnce) {
  const std::string expected = reference(bengali(), kBengali);
  addFont("/regular10", bengali(), 31);
  addFont("/regular12", bengali(), 31);
  addFont("/bold10", bengali(), 32);
  const auto draw = [&] {
    for (int row = 0; row < 8; row++) {
      for (const char* path : {"/regular10", "/regular12", "/bold10"}) EXPECT_EQ(shape(path, kBengali), expected);
      shape("/regular10", ("\xE0\xA6\x95\xE0\xA6\xBF" + std::string(row, 'x')).c_str());
    }
  };
  draw();
  EXPECT_EQ(flash::maps.size(), 2u);
  const int ready = count(kReady);
  const int opens = card::opens;
  const uint32_t handles = flash::nextHandle;
  EXPECT_EQ(handles - firstHandle, 2u);
  for (int move = 0; move < 10; move++) draw();
  EXPECT_EQ(count(kReady), ready);
  EXPECT_EQ(card::opens, opens);
  EXPECT_EQ(flash::nextHandle, handles);
}

TEST_F(FontShapingTest, KeepsShapersAfterAScope) {
  addFont("/b", bengali());
  xp_native_shape_scope(true);
  shape("/b", kBengali);
  xp_native_shape_scope(false);
  const int opens = card::opens;
  shape("/b", "\xE0\xA6\x95\xE0\xA6\xBF");
  EXPECT_EQ(card::opens, opens);
  EXPECT_EQ(count(kReady), 1);
}

TEST_F(FontShapingTest, KeepsRunsButNoPlanBetweenTexts) {
  addFont("/b", bengali());
  xp_native_shape_scope(true);
  const std::string expected = shape("/b", kBengali);
  const size_t working = ComplexShaper::memoryStats().current;
  xp_native_shape_scope(false);
  const auto between = ComplexShaper::memoryStats();
  EXPECT_LT(between.current, working);
  EXPECT_EQ(shape("/b", kBengali), expected);
  const auto after = ComplexShaper::memoryStats();
  EXPECT_EQ(after.shapedRuns, between.shapedRuns);
  EXPECT_GT(after.reusedRuns, between.reusedRuns);
}

TEST_F(FontShapingTest, KeepsNoShaperOnATightHeap) {
  const std::string expected = reference(bengali(), kBengali);
  addFont("/a", bengali(), 33);
  addFont("/b", bengali(), 34);
  shape("/a", kBengali);
  ESP.freeHeap = 47 * 1024;
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_TRUE(flash::maps.empty());
  EXPECT_EQ(ComplexShaper::memoryStats().current, 0u);
  // A scope keeps the last one until it ends.
  xp_native_shape_scope(true);
  shape("/a", kBengali);
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_EQ(flash::maps.size(), 1u);
  xp_native_shape_scope(false);
  EXPECT_TRUE(flash::maps.empty());
}

// What is kept must not make a text fail that the heap could shape alone. Each
// round refuses another allocation once, as a heap does that what is kept fills.
TEST_F(FontShapingTest, FreesKeptShapersWhenATextNeedsTheMemory) {
  const std::string expected = reference(bengali(), kBengali);
  addFont("/a", bengali(), 35);
  addFont("/b", bengali(), 36);
  int64_t calls = 1;
  int freed = 0;
  for (int64_t refused = 0; refused < calls; refused++) {
    xp_native_shape_release();
    ASSERT_EQ(shape("/a", kBengali), expected);
    ESP.freeHeapCalls = 0;
    ESP.emptyAtCall = refused;
    EXPECT_EQ(shape("/b", kBengali), expected) << "call " << refused;
    ESP.emptyAtCall = -1;
    calls = std::max(calls, ESP.freeHeapCalls);
    if (flash::maps.size() == 1) freed++;
  }
  EXPECT_GT(calls, 3);
  EXPECT_GT(freed, 0);
}

TEST_F(FontShapingTest, ReadsAChangedFileAfterARelease) {
  addFont("/f", bengali());
  shape("/f", kBengali);
  xp_native_shape_release();
  addFont("/f", tamil());
  EXPECT_EQ(shape("/f", kTamil), reference(tamil(), kTamil));
}

TEST_F(FontShapingTest, KeepsAtMostEightShapers) {
  const auto name = [](const int i) { return "/b" + std::to_string(i); };
  for (int i = 0; i < 9; i++) addFont(name(i).c_str(), bengali());  // one table, nine files
  for (int i = 0; i < 9; i++) shape(name(i).c_str(), kBengali);
  EXPECT_EQ(flash::nextHandle - firstHandle, 1u);
  const int opens = card::opens;
  shape(name(8).c_str(), kBengali);
  shape(name(1).c_str(), kBengali);
  EXPECT_EQ(card::opens, opens);
  shape(name(0).c_str(), kBengali);  // the least recently used one is gone
  EXPECT_GT(card::opens, opens);
}

TEST_F(FontShapingTest, MapsASmallTableToo) {
  addFont("/t", tamil());
  EXPECT_EQ(shape("/t", kTamil), reference(tamil(), kTamil));
  EXPECT_EQ(count(kCopy), 1);
}

TEST_F(FontShapingTest, CopiesADamagedSlotAgain) {
  addFont("/b", bengali());
  const std::string expected = reference(bengali(), kBengali);
  shape("/b", kBengali);
  xp_native_shape_release();
  flash::bytes[kSlot + 1000] ^= 0x55;  // table; the new copy takes the next empty slot
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_EQ(count("to flash slot 1"), 1);
  EXPECT_EQ(count(kCopy), 2);
  xp_native_shape_release();
  flash::bytes[0] ^= 0x55;  // both directory entries
  flash::bytes[16] ^= 0x55;
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_EQ(count(kCopy), 3);
  EXPECT_EQ(shape("/b", kBengali), expected);
  EXPECT_EQ(count(kCopy), 3);
}

TEST_F(FontShapingTest, RecyclesTheOldestSlotWhenAllAreInUse) {
  const std::string expected = reference(bengali(), kBengali);
  const auto name = [](const int i) { return "/b" + std::to_string(i); };
  for (int i = 1; i <= 9; i++) {
    addFont(name(i).c_str(), bengali(), static_cast<uint8_t>(i));
    EXPECT_EQ(shape(name(i).c_str(), kBengali), expected);
  }
  EXPECT_EQ(count(kCopy), 9);
  EXPECT_EQ(count("to flash slot 0"), 2);  // the ninth font replaced the first
  shape(name(2).c_str(), kBengali);
  EXPECT_EQ(count(kCopy), 9);
  shape(name(1).c_str(), kBengali);
  EXPECT_EQ(count(kCopy), 10);
}

TEST_F(FontShapingTest, RefusesALargeTableWhenTheCopyFailsAndDoesNotEraseAgain) {
  addFont("/b", bengali(), 21);
  flash::failWrites = true;
  const std::string plain = shape("/b", kBengali);
  EXPECT_NE(plain, reference(bengali(), kBengali));
  EXPECT_EQ(count("Flash copy to slot 0 failed"), 1);
  EXPECT_EQ(count(kRefused), 1);
  EXPECT_EQ(shape("/b", kBengali), plain);
  EXPECT_EQ(flash::erases, 1);
  EXPECT_EQ(count(kRefused), 1);
}

TEST_F(FontShapingTest, KeepsASmallTableInTheHeapWhenTheCopyFails) {
  auto table = tamil();
  addFont("/t", table, 22);
  flash::failWrites = true;
  EXPECT_EQ(shape("/t", kTamil), reference(tamil(), kTamil));
}

TEST_F(FontShapingTest, RefusesATableThatDoesNotMatchItsHash) {
  addFont("/b", bengali(), 23);
  card::files["/b"].back() ^= 1;
  const std::string plain = shape("/b", kBengali);
  EXPECT_EQ(shape("/b", kBengali), plain);
  EXPECT_EQ(count("failed verification after copy"), 1);
  EXPECT_EQ(flash::erases, 1);
}

TEST_F(FontShapingTest, WaitsForAFreeBlockWithoutTouchingFlash) {
  addFont("/b", bengali(), 25);
  ESP.largestBlock = 255;
  const std::string plain = shape("/b", kBengali);
  ESP.largestBlock = UINT32_MAX;
  EXPECT_NE(plain, reference(bengali(), kBengali));
  EXPECT_EQ(flash::erases, 0);
  EXPECT_EQ(count(kRefused), 0);
  EXPECT_EQ(shape("/b", kBengali), reference(bengali(), kBengali));
}

TEST_F(FontShapingTest, SurvivesACardThatFailsDuringTheCopy) {
  addFont("/b", bengali(), 24);
  card::failReadsAfter = 20000;
  EXPECT_NE(shape("/b", kBengali), reference(bengali(), kBengali));
  EXPECT_EQ(count("Flash copy to slot 0 failed"), 1);
}

#endif

}  // namespace
