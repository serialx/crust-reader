find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME DictionaryEngineOracle COMMAND ${CMAKE_COMMAND} -E env
  XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/oracle)
add_test(NAME DictionaryAbiContract COMMAND ${CMAKE_COMMAND} -E env
  XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/abi.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/abi --check-mutation)
add_test(NAME DictionaryCompressedLookupOracle COMMAND ${CMAKE_COMMAND} -E env
  XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/compressed --compressed)
add_test(NAME DictionarySelectionMissingData COMMAND ${CMAKE_COMMAND} -E env
  XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/selection --availability)

add_executable(DictionaryBandParity band.cpp)
target_link_libraries(DictionaryBandParity PRIVATE crosspoint_test_common)
target_compile_options(DictionaryBandParity PRIVATE -UNDEBUG)
add_test(NAME DictionaryBandParity COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/dictionary_engine/public.py $<TARGET_FILE:DictionaryBandParity>)

# The real vocabulary append needs the notes-test host feature, in its own target directory.
add_test(NAME DictionaryNativeFreeze COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/native_freeze/freeze.py dict --build ${CMAKE_CURRENT_BINARY_DIR}/native-freeze)
set_tests_properties(DictionaryNativeFreeze PROPERTIES PROCESSORS 3)
