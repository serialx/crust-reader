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
