add_executable(BmpStreamWriterTest BmpStreamWriterTest.cpp)

target_include_directories(BmpStreamWriterTest PRIVATE
  ${REPO_ROOT}/lib/GfxRenderer
  ${REPO_ROOT}/test/bmp_to_bmp/reference
  ${REPO_ROOT}/lib/Memory
)

target_link_libraries(BmpStreamWriterTest PRIVATE
  crosspoint_test_common
  GTest::gtest_main
)

gtest_discover_tests(BmpStreamWriterTest)
