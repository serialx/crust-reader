add_executable(LibraryOracle
  Oracle.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryCard.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryIndexFile.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryReaderAbi.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryText.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp
)
target_include_directories(LibraryOracle PRIVATE
  ${REPO_ROOT}/test/library_builder/stubs
  ${REPO_ROOT}/lib/FsHelpers
  ${REPO_ROOT}/lib/LibraryIndex
  ${REPO_ROOT}/lib/Serialization
  ${REPO_ROOT}/lib/Utf8
)
target_link_libraries(LibraryOracle PRIVATE crosspoint_test_common)
add_test(NAME LibraryOracleBytes COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/check.py $<TARGET_FILE:LibraryOracle>)

add_executable(LibraryRustAllocationTest
  RustAllocationTest.cpp
  ListDataTest.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryCard.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryIndexFile.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryReaderAbi.cpp
  ${REPO_ROOT}/lib/LibraryIndex/LibraryText.cpp
)
target_include_directories(LibraryRustAllocationTest PRIVATE
  ${REPO_ROOT}/test/ui_runtime
  ${REPO_ROOT}/test/library_builder/stubs
  ${REPO_ROOT}/lib/LibraryIndex
)
target_compile_definitions(LibraryRustAllocationTest PRIVATE XP_FFI_HOST_FAULT_INJECTION)
target_link_libraries(LibraryRustAllocationTest PRIVATE crosspoint_test_common GTest::gtest_main)
gtest_discover_tests(LibraryRustAllocationTest)

add_test(NAME LibraryRecoveryBytes COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/check.py $<TARGET_FILE:LibraryOracle> recovery-v5.bin.gz --recovery)

add_test(NAME HomeLibraryOracleBytes COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/check.py $<TARGET_FILE:LibraryOracle>)
add_test(NAME HomeLibraryRecoveryBytes COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/check.py $<TARGET_FILE:LibraryOracle> recovery-v5.bin.gz --recovery)
set_tests_properties(HomeLibraryOracleBytes HomeLibraryRecoveryBytes PROPERTIES ENVIRONMENT "XP_ORACLE_HOME=1")
add_test(NAME HomeLibraryPublicBytes COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/check.py $<TARGET_FILE:LibraryOracle> --public $<TARGET_FILE:LibraryOracle>)

add_test(NAME bookn_menu COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/bookn/check.py)
add_test(NAME home1_card_parity COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/home1/check.py)
