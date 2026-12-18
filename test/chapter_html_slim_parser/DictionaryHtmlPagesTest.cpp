#include <Arduino.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <gtest/gtest.h>

#include "src/util/DictHtmlPages.h"
#include "test/ScopedTempDir.h"

namespace {

class DictionaryHtmlPagesTest : public ::testing::Test {
 protected:
  ScopedTempDir tempDir;
  GfxRenderer renderer;
  std::vector<std::unique_ptr<Page>> pages;

  void SetUp() override {
    ESP = {};
    renderer.sdFont = true;
    Storage.dictionaryTempPath = (tempDir.path() / "dicthtml.tmp").string();
  }
  void TearDown() override {
    Storage.dictionaryTempPath.clear();
    ESP = {};
  }

  void expectEarlyStop(uint32_t freeHeap, uint32_t maxAllocHeap) {
    std::string definition;
    for (int i = 0; i < 100; ++i) definition += "<p>one two three four five six seven eight</p>";
    renderer.onFontPrepare = [=] {
      ESP.freeHeap = freeHeap;
      ESP.maxAllocHeap = maxAllocHeap;
    };
    EXPECT_FALSE(buildDictionaryHtmlPages(renderer, definition, 160, 16, pages));
    EXPECT_TRUE(pages.empty());
    EXPECT_EQ(renderer.fontPreparations, 1u);
    EXPECT_FALSE(Storage.exists(Storage.dictionaryTempPath.c_str()));
  }
};

TEST_F(DictionaryHtmlPagesTest, SmallDefinitionKeepsStyledPages) {
  ASSERT_TRUE(buildDictionaryHtmlPages(renderer, "<p>one <b>two</b> three</p>", 160, 64, pages));
  ASSERT_EQ(pages.size(), 1u);
  EXPECT_FALSE(pages.front()->elementCount() == 0);
  EXPECT_FALSE(Storage.exists(Storage.dictionaryTempPath.c_str()));
}

TEST_F(DictionaryHtmlPagesTest, SkipsImagesAndAltTextWithoutMovingWords) {
  std::vector<std::unique_ptr<Page>> reference;
  ASSERT_TRUE(buildDictionaryHtmlPages(renderer, "<p>one two</p>", 160, 64, reference));
  ASSERT_EQ(reference.size(), 1u);
  ASSERT_EQ(reference.front()->elementCount(), 1u);
  const auto line = reference.front()->element(0);
  const auto expected = line.textBlock();
  ASSERT_EQ(expected.wordCount(), 2u);

  for (const char* image : {"<img src='photo.jpg' alt='photo'>", "<img src='icon.png' width='65535' height='65535'>",
                            "<img src='data:image/png;base64,broken' alt='corrupt'>", "<img alt='missing'>"}) {
    SCOPED_TRACE(image);
    ASSERT_TRUE(buildDictionaryHtmlPages(renderer, std::string("<p>one ") + image + "two</p>", 160, 64, pages));
    ASSERT_EQ(pages.size(), 1u);
    ASSERT_EQ(pages.front()->elementCount(), 1u);
    const auto element = pages.front()->element(0);
    ASSERT_EQ(element.getTag(), TAG_PageLine);
    EXPECT_EQ(element.xPos, line.xPos);
    EXPECT_EQ(element.yPos, line.yPos);
    const auto actual = element.textBlock();
    ASSERT_EQ(actual.wordCount(), expected.wordCount());
    for (uint16_t i = 0; i < expected.wordCount(); ++i) {
      EXPECT_STREQ(actual.wordText(i), expected.wordText(i));
      EXPECT_EQ(actual.wordXpos(i), expected.wordXpos(i));
    }
    EXPECT_FALSE(Storage.exists(Storage.dictionaryTempPath.c_str()));
  }
}

TEST_F(DictionaryHtmlPagesTest, ImageOnlyDefinitionKeepsOneEmptyStyledPage) {
  ASSERT_TRUE(buildDictionaryHtmlPages(renderer, "<img src='photo.jpg' alt='photo'>", 160, 64, pages));
  ASSERT_EQ(pages.size(), 1u);
  EXPECT_EQ(pages.front()->elementCount(), 0u);
  EXPECT_FALSE(Storage.exists(Storage.dictionaryTempPath.c_str()));
}

TEST_F(DictionaryHtmlPagesTest, LowHeadroomStopsBeforePreparingAnotherParagraph) {
  expectEarlyStop(30 * 1024, UINT32_MAX);
}

TEST_F(DictionaryHtmlPagesTest, FragmentationStopsBeforePreparingAnotherParagraph) {
  expectEarlyStop(UINT32_MAX, 24 * 1024);
}

TEST_F(DictionaryHtmlPagesTest, LowEntryHeapAvoidsStartingParser) {
  ESP.freeHeap = 60 * 1024;
  EXPECT_FALSE(buildDictionaryHtmlPages(renderer, "<p>one two three</p>", 160, 16, pages));
  EXPECT_TRUE(pages.empty());
  EXPECT_EQ(renderer.fontPreparations, 0u);
}

TEST_F(DictionaryHtmlPagesTest, PageCountLimitAlsoStopsParsing) {
  std::string definition;
  for (int i = 0; i < 100; ++i) definition += "<p>one two three four five six seven eight</p>";
  EXPECT_FALSE(buildDictionaryHtmlPages(renderer, definition, 160, 16, pages));
  EXPECT_TRUE(pages.empty());
  EXPECT_LT(renderer.fontPreparations, 100u);
  EXPECT_FALSE(Storage.exists(Storage.dictionaryTempPath.c_str()));
}

}  // namespace

TEST_F(DictionaryHtmlPagesTest, ArenaSlotCanBeCommittedClearedAndReused) {
  ASSERT_TRUE(buildDictionaryHtmlPages(renderer, "<p>one <b>two</b></p>", 160, 64, pages));
  const auto source = pages.front()->sourceBytes();
  XpPageInfo info{};
  uint32_t visible = 0;
  ASSERT_EQ(xp_page_info(source.data(), source.size(), &info, &visible), 0u);
  HtmlPages candidate, current;
  ASSERT_TRUE(candidate.reserve(1));
  auto* arena = candidate.append(info, visible);
  ASSERT_NE(arena, nullptr);
  memcpy(arena, source.data(), source.size());
  ASSERT_EQ(candidate.append(info, visible), nullptr);
  current = std::move(candidate);
  ASSERT_TRUE(candidate.empty());
  ASSERT_TRUE(candidate.reserve(1));
  ASSERT_NE(candidate.append(info, visible), nullptr);
  candidate.clear();
  EXPECT_TRUE(candidate.empty());
  ASSERT_EQ(current.size(), 1u);
  const auto line = current[0]->element(0).textBlock();
  ASSERT_EQ(line.wordCount(), 2u);
  EXPECT_STREQ(line.wordText(1), "two");
  current.clear();
  EXPECT_TRUE(current.empty());
}

TEST_F(DictionaryHtmlPagesTest, MalformedAfterCompletedPageClearsPartialResult) {
  EXPECT_FALSE(buildDictionaryHtmlPages(renderer, "<p>one</p><p>two</p><p>three</bad>", 160, 16, pages));
  EXPECT_TRUE(pages.empty());
  EXPECT_FALSE(Storage.exists(Storage.dictionaryTempPath.c_str()));
}
