find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/ParagraphTrace.cpp
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/instrument_layout.py
    ${REPO_ROOT}/lib/Epub/Epub/Paragraph.cpp ${CMAKE_CURRENT_BINARY_DIR}/ParagraphTrace.cpp
  DEPENDS ${REPO_ROOT}/lib/Epub/Epub/Paragraph.cpp instrument_layout.py
  VERBATIM)
add_custom_command(OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/ChapterTrace.cpp
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/instrument_chapter.py
    ${REPO_ROOT}/lib/Epub/Epub/parsers/ChapterPlatform.cpp ${CMAKE_CURRENT_BINARY_DIR}/ChapterTrace.cpp
  DEPENDS ${REPO_ROOT}/lib/Epub/Epub/parsers/ChapterPlatform.cpp
    instrument_chapter.py
  VERBATIM)
add_executable(SectionGoldenDump
  ${REPO_ROOT}/lib/expat/ExpatErrors.cpp
  SectionGoldenDump.cpp
  ImageDecoderStub.cpp
  ${REPO_ROOT}/lib/Epub/Epub/SectionPlatform.cpp
  ${REPO_ROOT}/test/section_io/SectionTestCodec.cpp
  ${REPO_ROOT}/lib/Epub/Epub/Page.cpp
  ${REPO_ROOT}/lib/Epub/Epub/blocks/TextBlock.cpp
  ${REPO_ROOT}/lib/Epub/Epub/blocks/ImageBlock.cpp
  ${CMAKE_CURRENT_BINARY_DIR}/ParagraphTrace.cpp
  ${REPO_ROOT}/lib/Epub/Epub/CjkBreaks.cpp
  ${CMAKE_CURRENT_BINARY_DIR}/ChapterTrace.cpp
  ${REPO_ROOT}/lib/Epub/Epub/css/CssPlatform.cpp
  ${REPO_ROOT}/lib/Epub/Epub/converters/ImageDimsProbe.cpp
  ${REPO_ROOT}/lib/Epub/Epub/htmlEntities.cpp
  ${REPO_ROOT}/lib/Epub/Epub/hyphenation/Hyphenator.cpp
  ${REPO_ROOT}/lib/MiniBidi/RustBidi.cpp

  ${REPO_ROOT}/lib/Utf8/Utf8.cpp
  ${REPO_ROOT}/lib/FsHelpers/FsHelpers.cpp
)
target_include_directories(SectionGoldenDump PRIVATE
  ${REPO_ROOT}/lib/Epub/Epub/parsers
  ${CMAKE_CURRENT_SOURCE_DIR}
  ${CMAKE_CURRENT_SOURCE_DIR}/stubs
  ${REPO_ROOT}/lib/FsHelpers
  ${REPO_ROOT}/test/fs_helpers/stubs
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs
  ${REPO_ROOT}/src
  ${REPO_ROOT}/lib
  ${REPO_ROOT}/lib/Epub
  ${REPO_ROOT}/lib/Epub/Epub
  ${REPO_ROOT}/lib/Epub/Epub/css
  ${REPO_ROOT}/lib/AsciiText
  ${REPO_ROOT}/lib/EpdFont
  ${REPO_ROOT}/lib/GfxRenderer
  ${REPO_ROOT}/lib/Utf8
  ${REPO_ROOT}/lib/Memory
  ${REPO_ROOT}/lib/GifSupport
  ${REPO_ROOT}/lib/PngDiagnostics
  ${REPO_ROOT}/lib/Serialization
  ${REPO_ROOT}/lib/MiniBidi
  ${REPO_ROOT}/lib/XmlParserUtils
)
include(${REPO_ROOT}/test/reader_section/fixture.cmake)
reader_section_trace_archive()
get_target_property(SECTION_COMMON_INCLUDES crosspoint_test_common INTERFACE_INCLUDE_DIRECTORIES)
get_target_property(SECTION_COMMON_OPTIONS crosspoint_test_common INTERFACE_COMPILE_OPTIONS)
target_include_directories(SectionGoldenDump PRIVATE ${SECTION_COMMON_INCLUDES})
target_compile_options(SectionGoldenDump PRIVATE ${SECTION_COMMON_OPTIONS})
target_link_libraries(SectionGoldenDump PRIVATE reader_section_trace)
find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME SectionGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/run.py --dump $<TARGET_FILE:SectionGoldenDump>)
add_test(NAME SectionGoldenComparator COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_oracle.py)
add_test(NAME SectionReadGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/read_oracle.py --dump $<TARGET_FILE:SectionGoldenDump>
  --output ${CMAKE_CURRENT_SOURCE_DIR}/goldens/reads.json.gz --verify)

add_test(NAME LayoutGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/run.py --dump $<TARGET_FILE:SectionGoldenDump> --layout)

add_test(NAME ChapterOperationGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/run.py --dump $<TARGET_FILE:SectionGoldenDump> --ops)
add_test(NAME ChapterOperationInstrumentation COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_chapter_trace.py)
add_test(NAME SectionPartialReadGoldens COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/read_oracle.py --dump $<TARGET_FILE:SectionGoldenDump>
  --output ${CMAKE_CURRENT_SOURCE_DIR}/goldens/partials.json.gz --partial --verify)

add_test(NAME SectionCodecCoverage COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_codec_coverage.py --dump $<TARGET_FILE:SectionGoldenDump>)
add_test(NAME SectionMutationRules COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_read_oracle.py)
add_test(NAME SectionAnchorBounds COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/test_anchor_bounds.py --dump $<TARGET_FILE:SectionGoldenDump>)

target_sources(SectionGoldenDump PRIVATE ${REPO_ROOT}/test/page_codec_diff/Serialization.cpp)
target_compile_definitions(SectionGoldenDump PRIVATE XP_PAGE_CODEC_TEST=1)

target_sources(SectionGoldenDump PRIVATE ${REPO_ROOT}/test/page_codec_diff/TextSerialization.cpp)

reader_section_fixture(SectionGoldenDump --trace)
