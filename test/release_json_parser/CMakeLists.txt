add_executable(ReleaseJsonParserTest
  ReleaseJsonParserTest.cpp
  ${REPO_ROOT}/freeink-sdk/libs/network/JsonSax/src/StreamingJsonParser.cpp
)
target_include_directories(ReleaseJsonParserTest PRIVATE
  ${REPO_ROOT}/freeink-sdk/libs/network/JsonSax/include
)
target_compile_options(ReleaseJsonParserTest PRIVATE -Wall -Wextra -pedantic)
target_link_libraries(ReleaseJsonParserTest PRIVATE GTest::gtest_main)
add_dependencies(ReleaseJsonParserTest xp_ffi_host_build)
gtest_discover_tests(ReleaseJsonParserTest)
add_test(NAME ReleaseComparison.Replay COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/build.py ${XP_FFI_HOST_ARCHIVE} $<TARGET_FILE:ReleaseJsonParserTest>)
