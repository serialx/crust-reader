add_executable(ChapterHtmlSlimParserTest
  ${REPO_ROOT}/lib/expat/ExpatErrors.cpp
  ${REPO_ROOT}/lib/Epub/Epub/hyphenation/Hyphenator.cpp
  ChapterHtmlSlimParserTest.cpp
  ParserLinkStubs.cpp
  DictionaryHtmlPagesTest.cpp
  ${REPO_ROOT}/src/util/DictHtmlPages.cpp
  ${REPO_ROOT}/lib/Epub/Epub/Page.cpp
  ${REPO_ROOT}/test/section_io/SectionTestCodec.cpp
  ${REPO_ROOT}/lib/Epub/Epub/blocks/TextBlock.cpp
  ${REPO_ROOT}/lib/Epub/Epub/CjkBreaks.cpp
  ${REPO_ROOT}/lib/MiniBidi/RustBidi.cpp

  ${REPO_ROOT}/lib/Epub/Epub/parsers/ChapterPlatform.cpp
  ${REPO_ROOT}/lib/Epub/Epub/css/CssPlatform.cpp
  ${REPO_ROOT}/lib/Epub/Epub/Paragraph.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDimsProbe.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp
  ${REPO_ROOT}/lib/Epub/Epub/htmlEntities.cpp
)

target_include_directories(ChapterHtmlSlimParserTest PRIVATE
  ${CMAKE_CURRENT_SOURCE_DIR}/stubs
  ${REPO_ROOT}/src
  ${REPO_ROOT}/lib
  ${REPO_ROOT}/lib/Epub
  ${REPO_ROOT}/lib/Epub/Epub
  ${REPO_ROOT}/lib/Epub/Epub/parsers
  ${REPO_ROOT}/lib/Epub/Epub/css
  ${REPO_ROOT}/lib/AsciiText
  ${REPO_ROOT}/lib/EpdFont
  ${REPO_ROOT}/lib/Utf8
  ${REPO_ROOT}/lib/Memory
  ${REPO_ROOT}/lib/Serialization
  ${REPO_ROOT}/lib/MiniBidi
  ${REPO_ROOT}/lib/FsHelpers
  ${REPO_ROOT}/lib/XmlParserUtils
)

target_link_libraries(ChapterHtmlSlimParserTest PRIVATE
  crosspoint_test_common
  xp_ffi_host
  GTest::gtest_main
)

gtest_discover_tests(ChapterHtmlSlimParserTest)

include(${REPO_ROOT}/test/cmake/xp_ffi_host.cmake)
target_link_libraries(ChapterHtmlSlimParserTest PRIVATE xp_ffi_host)
target_compile_definitions(ChapterHtmlSlimParserTest PRIVATE XP_FFI_HOST_FAULT_INJECTION XP_PARA_LINK_FAULT_INJECTION XP_CHAPTER_SINK_FAULT_INJECTION)

target_sources(ChapterHtmlSlimParserTest PRIVATE ${REPO_ROOT}/test/page_codec_diff/TextSerialization.cpp)
target_sources(ChapterHtmlSlimParserTest PRIVATE ${REPO_ROOT}/test/page_codec_diff/Serialization.cpp)
target_compile_definitions(ChapterHtmlSlimParserTest PRIVATE XP_PAGE_CODEC_TEST=1)

target_sources(ChapterHtmlSlimParserTest PRIVATE ChapterStorageRetryTest.cpp)
