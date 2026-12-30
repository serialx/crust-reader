find_package(Python3 REQUIRED COMPONENTS Interpreter)
# Generate the same adapter as the standalone probe. Requests.cpp includes
# xp_ffi_host.cpp with allocation tracking, so link the archive directly.
set(normalizer ${CMAKE_CURRENT_BINARY_DIR}/Normalize.cpp)
add_custom_command(OUTPUT ${normalizer}
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py
    --build ${CMAKE_CURRENT_BINARY_DIR} --emit-normalizer
  DEPENDS oracle.py ${REPO_ROOT}/src/util/DictHtmlPages.cpp ${REPO_ROOT}/src/util/Dictionary.h
  VERBATIM)
add_executable(DictionaryProbe Probe.cpp Requests.cpp ${normalizer}
  ${REPO_ROOT}/src/util/Dictionary.cpp ${REPO_ROOT}/src/util/DictionaryRegistry.cpp
  ${REPO_ROOT}/src/util/DictZip.cpp ${REPO_ROOT}/lib/Epub/Epub/CjkBreaks.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp ${REPO_ROOT}/lib/InflateReader/InflateReader.cpp)
target_include_directories(DictionaryProbe PRIVATE stubs ${CMAKE_CURRENT_SOURCE_DIR}
  ${REPO_ROOT}/src/util ${REPO_ROOT}/rust/crates/xp-ffi/include ${REPO_ROOT}/lib/Utf8
  ${REPO_ROOT}/lib/InflateReader ${REPO_ROOT}/test/sdfont_legacy/abi
  ${REPO_ROOT}/test/font_cache/legacy ${REPO_ROOT}/test/reader_lifecycle)
target_compile_options(DictionaryProbe PRIVATE -O2 -UNDEBUG)
target_compile_definitions(DictionaryProbe PRIVATE XP_TEST_REGISTRY_LOOKUP XP_TEST_REGISTRY_DISCOVERY
  XP_APP_TEST XP_SD_FONT_CATALOG)
add_dependencies(DictionaryProbe xp_ffi_host_build)
target_link_libraries(DictionaryProbe PRIVATE ${XP_FFI_HOST_ARCHIVE})

add_test(NAME DictionaryEngineOracle COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py --probe $<TARGET_FILE:DictionaryProbe>
  --build ${CMAKE_CURRENT_BINARY_DIR}/oracle)
add_test(NAME DictionaryAbiContract COMMAND ${CMAKE_COMMAND} -E env
  XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/abi.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/abi --check-mutation)
add_test(NAME DictionaryCompressedLookupOracle COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py --probe $<TARGET_FILE:DictionaryProbe>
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
