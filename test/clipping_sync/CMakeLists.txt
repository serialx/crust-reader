# Release transport against the shared host archive and both scratch policies.
foreach(chip ESP32C3 ESP32S3)
  set(target ClippingSync${chip})
  add_executable(${target} ClippingSyncTest.cpp ${REPO_ROOT}/test/notes/legacy/ClippingSync.cpp
    ${REPO_ROOT}/test/notes/legacy/ClippingStore.cpp ${REPO_ROOT}/lib/Utf8/Utf8.cpp ${REPO_ROOT}/lib/Memory/BuildScratch.cpp)
  target_compile_options(${target} PRIVATE -UNDEBUG -fno-exceptions)
  target_compile_definitions(${target} PRIVATE CONFIG_IDF_TARGET_${chip}=1
    FREEINK_DEVICE_X3=$<STREQUAL:${chip},ESP32C3>)
  target_link_libraries(${target} PRIVATE crosspoint_test_common)
  target_include_directories(${target} BEFORE PRIVATE ${REPO_ROOT}/src/clippings ../build_scratch/stubs stubs ../clipping_store/stubs
    ../library_builder/stubs ${REPO_ROOT}/test ${REPO_ROOT}/test/reader_lifecycle ${REPO_ROOT}/src
    ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/lib/Serialization ${REPO_ROOT}/lib/Utf8 ${XP_TEST_ARDUINOJSON_SRC})
  add_test(NAME clipping_sync_${chip} COMMAND ${target})
endforeach()

# Run the shipping client too. Its direct SDK imports need a separate host archive.
add_test(NAME clipping_sync_loopback
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
          "ARDUINOJSON_DIR=${XP_TEST_ARDUINOJSON_SRC}" sh ${CMAKE_CURRENT_SOURCE_DIR}/run.sh)
add_test(NAME vocabulary_and_selection
  COMMAND sh ${REPO_ROOT}/test/notes/run.sh)
# The two notes tests use the same release features. Keep their final
# archives separate while Cargo reuses the matching dependencies.
set_tests_properties(vocabulary_and_selection PROPERTIES
  ENVIRONMENT "CARGO_BUILD_BUILD_DIR=${CMAKE_BINARY_DIR}/dictionary_engine/native-freeze/notes-host")
set_tests_properties(clipping_sync_loopback PROPERTIES
  ENVIRONMENT "CARGO_BUILD_BUILD_DIR=${reader_root}/shipping")
set_tests_properties(clipping_sync_loopback vocabulary_and_selection PROPERTIES RESOURCE_LOCK notes_archive)
add_test(NAME selection_directory_loan
  COMMAND ${CMAKE_COMMAND} -E env "XP_TEST_RUST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
    ${Python3_EXECUTABLE} ${REPO_ROOT}/test/notes/directory.py)
set_tests_properties(selection_directory_loan PROPERTIES WORKING_DIRECTORY "${REPO_ROOT}")
