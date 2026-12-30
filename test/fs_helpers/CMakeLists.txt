add_executable(FsHelpersTest
  FsHelpersTest.cpp
  ${REPO_ROOT}/lib/FsHelpers/FsHelpers.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp
)

target_include_directories(FsHelpersTest PRIVATE
  ${CMAKE_CURRENT_SOURCE_DIR}/stubs
  ${REPO_ROOT}/lib/FsHelpers
  ${REPO_ROOT}/lib/Utf8
)

target_link_libraries(FsHelpersTest PRIVATE
  crosspoint_test_common
  GTest::gtest_main
)

gtest_discover_tests(FsHelpersTest)

add_executable(FileNamesProbe Names.cpp
  ${REPO_ROOT}/lib/FsHelpers/FsHelpers.cpp ${REPO_ROOT}/lib/Utf8/Utf8.cpp)
target_include_directories(FileNamesProbe PRIVATE stubs ${REPO_ROOT}/lib/FsHelpers ${REPO_ROOT}/lib/Utf8)
target_link_libraries(FileNamesProbe PRIVATE crosspoint_test_common)
add_test(NAME FileNameBytes COMMAND ${XP_FFI_CARGO} run --locked --offline
  --manifest-path ${REPO_ROOT}/rust/Cargo.toml --target-dir ${CMAKE_BINARY_DIR}/rust-test-target
  -p xp-core --example file_names -- $<TARGET_FILE:FileNamesProbe>)
