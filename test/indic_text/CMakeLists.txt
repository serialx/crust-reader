add_executable(IndicTextTest
  IndicTextTest.cpp
  ${SHAPER_REFERENCE}/IndicReorder.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp
)

target_include_directories(IndicTextTest PRIVATE
  ${SHAPER_REFERENCE}
  ${REPO_ROOT}/lib/Utf8
)

target_link_libraries(IndicTextTest PRIVATE
  crosspoint_test_common
  GTest::gtest_main
)

gtest_discover_tests(IndicTextTest)
