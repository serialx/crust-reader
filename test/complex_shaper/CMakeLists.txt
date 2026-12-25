# The second program has the nesting limit of a board without PSRAM.
foreach(limit 8 2)
  set(test ComplexShaperTest)
  if(limit EQUAL 2)
    set(test ComplexShaperTwoLevelTest)
  endif()
  add_executable(${test}
    ComplexShaperTest.cpp
    ${REPO_ROOT}/lib/EpdFont/ComplexShaper.cpp
    ${REPO_ROOT}/lib/Utf8/Utf8.cpp
    ${OT_SHAPER_SOURCES}
  )
  target_include_directories(${test} PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/stubs
    ${REPO_ROOT}/lib/EpdFont
    ${OT_SHAPER_INCLUDE_DIR}
    ${REPO_ROOT}/lib/Utf8
  )
  target_compile_definitions(${test} PRIVATE
    SHAPING_FIXTURE_DIR="${CMAKE_CURRENT_SOURCE_DIR}/data"
    OT_MAX_NESTING_LEVEL=${limit}
  )
  target_link_libraries(${test} PRIVATE
    crosspoint_test_common
    GTest::gtest_main
  )
  if(limit EQUAL 2)
    gtest_discover_tests(${test} TEST_PREFIX "TwoLevels.")
  else()
    gtest_discover_tests(${test})
  endif()
endforeach()
