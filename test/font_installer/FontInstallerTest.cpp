#include <FontInstaller.h>
#include <HalStorage.h>
#include <Logging.h>
#include <gtest/gtest.h>

#include <cstdlib>
#include <string>
#include <vector>

#include "CrossPointSettings.h"

uint8_t CrossPointSettings::defaultDoublePwrBtn() { return IGNORE; }
void CrossPointSettings::resetSdFontFamily() { std::abort(); }

class FontInstallerTest : public testing::Test {
 protected:
  static constexpr const char* path = "/fonts/Test/Regular.cpfont";

  void SetUp() override {
    booktest::files = {{path, {'C', 'P', 'F', 'O', 'N', 'T', 0, 0}}};
    booktest::calls = 0;
    booktest::fail = 0;
    store_test::logs.clear();
  }
};

TEST_F(FontInstallerTest, RejectsReadErrorBeforeCheckingMagic) {
  booktest::fail = 2;  // Fail the read after a successful open, without copying any bytes.
  EXPECT_FALSE(FontInstaller::validateCpfontFile(path));
  EXPECT_EQ(store_test::logs, (std::vector<std::string>{"ERR:FONT:Failed to read magic in: " + std::string(path)}));
  EXPECT_EQ(booktest::calls, 3u);  // open, read, close
}

TEST_F(FontInstallerTest, RejectsShortReadBeforeCheckingMagic) {
  booktest::files.at(path).pop_back();
  EXPECT_FALSE(FontInstaller::validateCpfontFile(path));
  EXPECT_EQ(store_test::logs,
            (std::vector<std::string>{"ERR:FONT:File too small: " + std::string(path) + " (7 bytes)"}));
  EXPECT_EQ(booktest::calls, 3u);
}

TEST_F(FontInstallerTest, AcceptsCompleteMagicWithPayload) {
  booktest::files.at(path).push_back(42);
  EXPECT_TRUE(FontInstaller::validateCpfontFile(path));
  EXPECT_TRUE(store_test::logs.empty());
}

TEST_F(FontInstallerTest, RejectsCompleteWrongMagic) {
  booktest::files.at(path).back() = 1;
  EXPECT_FALSE(FontInstaller::validateCpfontFile(path));
  EXPECT_EQ(store_test::logs, (std::vector<std::string>{"ERR:FONT:Bad magic in: " + std::string(path)}));
}

// Frozen fd624d61d implementations. Rename their entry points in this translation unit.
#include <ReaderFontSizes.h>

#include <cctype>

namespace original {
struct FontInstaller {
  static bool isValidFamilyName(const char*);
  static bool isValidCpfontFilename(const char*);
  static bool isValidVectorFontFilename(const char*);
};
#include "frozen/validators.inc"
}  // namespace original

#define snapToNearestPointSize originalSnap
#define readerFontPointSizes originalSizes
std::vector<uint8_t> originalSizes(const XpSdChoices&);
#include "frozen/ReaderFontSizes.cpp"
#undef readerFontPointSizes
#undef snapToNearestPointSize

TEST(FontPolicy, NamesAndExtensions) {
  auto compare = [](const char* name) {
    EXPECT_EQ(original::FontInstaller::isValidFamilyName(name), FontInstaller::isValidFamilyName(name));
    EXPECT_EQ(original::FontInstaller::isValidCpfontFilename(name), FontInstaller::isValidCpfontFilename(name));
    EXPECT_EQ(original::FontInstaller::isValidVectorFontFilename(name), FontInstaller::isValidVectorFontFilename(name));
  };
  compare(nullptr);
  compare("");
  for (const auto* suffix : {"", ".cpfont", ".CpFoNt", ".ttf", ".OTF", ".ttc", ".ttf."}) {
    compare(suffix);
    for (unsigned byte = 0; byte < 256; ++byte) {
      compare((std::string("Noto") + static_cast<char>(byte) + "Sans_10" + suffix).c_str());
    }
  }
  EXPECT_FALSE(FontInstaller::isValidCpfontFilename("Noto/Sans.cpfont"));
  EXPECT_TRUE(FontInstaller::isValidCpfontFilename("Noto-Sans.cpfont"));
}

TEST(FontPolicy, SizesAndTies) {
  for (uint32_t mask = 0; mask < 8192; ++mask) {
    EXPECT_EQ(xp_font_ui_supported(false, false, mask), (mask & 0x1500) == 0x1500);
    EXPECT_FALSE(xp_font_ui_supported(true, false, mask));
    EXPECT_TRUE(xp_font_ui_supported(true, true, mask));
  }
  EXPECT_EQ(originalSizes(nullptr, "missing"), readerFontPointSizes(nullptr, "missing"));
  EXPECT_EQ(originalSizes(nullptr, nullptr), readerFontPointSizes(nullptr, nullptr));
  EXPECT_EQ(snapToNearestPointSize(nullptr, 3, 19), 19);
  for (unsigned i = 0; i < 256; ++i) {
    const uint8_t sizes[]{static_cast<uint8_t>(i), static_cast<uint8_t>(255 - i)};
    for (unsigned point = 0; point < 256; ++point)
      EXPECT_EQ(originalSnap(sizes, 2, point), snapToNearestPointSize(sizes, 2, point));
    XpSdChoices choices{};
    choices.sizes[i / 32] |= 1u << (i % 32);
    EXPECT_EQ(originalSizes(choices), readerFontPointSizes(choices));
  }
  const uint8_t tie[]{12, 16};
  EXPECT_EQ(snapToNearestPointSize(tie, 2, 14), 12);
}
