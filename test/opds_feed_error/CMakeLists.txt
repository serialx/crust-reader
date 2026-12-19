add_executable(OpdsFeedErrorTest
  OpdsFeedErrorTest.cpp
)

target_include_directories(OpdsFeedErrorTest PRIVATE
  ${CMAKE_CURRENT_SOURCE_DIR}/native
)

target_link_libraries(OpdsFeedErrorTest PRIVATE
  crosspoint_test_common
  GTest::gtest_main
)

gtest_discover_tests(OpdsFeedErrorTest)
