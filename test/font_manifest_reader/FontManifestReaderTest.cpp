#include <gtest/gtest.h>

#include <fstream>

#include "FontManifestReader.h"
#include "test/ScopedTempDir.h"

TEST(FontManifestReader, RevisitsOnlyRootFamiliesAcrossBufferBoundaries) {
  ScopedTempDir dir;
  const auto path = dir.path() / "manifest.json";
  std::ofstream(path) << R"({"unknown":{"families":[{}]},"padding":")" << std::string(520, 'x')
                      << R"(","famili\u0065s":[{"name":"A,]"},{"name":"B"}],"version":1})";
  HalFile file;
  ASSERT_TRUE(file.open(path.c_str(), "rb"));
  FontManifestReader reader(file);
  auto input = reader.source();
  XpJsonSpan root{}, families{};
  ASSERT_TRUE(xp_json_document(&input, 10, &root));
  ASSERT_TRUE(xp_json_member(&input, root, reinterpret_cast<const uint8_t*>("families"), 8, &families));
  for (int pass = 0; pass < 2; ++pass) {
    size_t cursor = 0;
    XpJsonSpan family{};
    for (const char* name : {"A,]", "B"}) {
      ASSERT_TRUE(xp_json_element(&input, families, &cursor, &family));
      char actual[8]{};
      XpJsonSpan field{};
      size_t size = 0;
      ASSERT_TRUE(xp_json_member(&input, family, reinterpret_cast<const uint8_t*>("name"), 4, &field));
      ASSERT_TRUE(xp_json_cstring(&input, field, reinterpret_cast<uint8_t*>(actual), sizeof(actual), &size));
      EXPECT_EQ(size, strlen(name));
      EXPECT_STREQ(name, actual);
    }
    ASSERT_TRUE(xp_json_element(&input, families, &cursor, &family));
    EXPECT_EQ(family.kind, XP_JSON_MISSING);
  }
}

TEST(FontManifestReader, RejectsTruncatedArrayAfterValidFamily) {
  ScopedTempDir dir;
  const auto path = dir.path() / "short.json";
  std::ofstream(path) << R"({"families":[{"name":"A"},)";
  HalFile file;
  ASSERT_TRUE(file.open(path.c_str(), "rb"));
  FontManifestReader reader(file);
  auto input = reader.source();
  XpJsonSpan root{};
  EXPECT_FALSE(xp_json_document(&input, 10, &root));
}
