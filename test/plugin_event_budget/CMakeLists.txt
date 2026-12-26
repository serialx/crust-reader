add_executable(PluginEventBudgetTest
  DrainTest.cpp
  ../plugin_policy/scan/Refresh.cpp
  ${REPO_ROOT}/src/util/PluginEventIo.cpp
  ${REPO_ROOT}/src/util/PluginHttpIo.cpp
)
target_include_directories(PluginEventBudgetTest PRIVATE
  ${CMAKE_CURRENT_SOURCE_DIR}/stubs
  ${REPO_ROOT}/src
  ${CMAKE_CURRENT_SOURCE_DIR}/../ui_runtime
  ${CMAKE_CURRENT_SOURCE_DIR}/../sdfont_legacy/abi
)
target_link_libraries(PluginEventBudgetTest PRIVATE crosspoint_test_common GTest::gtest_main)
gtest_discover_tests(PluginEventBudgetTest)

add_test(NAME SleepNetwork COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/sleep_network.py)
set_tests_properties(SleepNetwork PROPERTIES ENVIRONMENT "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}")
