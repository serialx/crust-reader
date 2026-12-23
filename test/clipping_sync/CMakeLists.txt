# Same sources and chip branches as run.sh, against the archive of the host lane.
foreach(chip ESP32C3 ESP32S3)
  set(target ClippingSync${chip})
  add_executable(${target} ClippingSyncTest.cpp ${REPO_ROOT}/src/clippings/ClippingSync.cpp
    ${REPO_ROOT}/src/ClippingStore.cpp ${REPO_ROOT}/lib/Utf8/Utf8.cpp ${REPO_ROOT}/lib/Memory/BuildScratch.cpp)
  target_compile_options(${target} PRIVATE -UNDEBUG -fno-exceptions)
  target_compile_definitions(${target} PRIVATE CONFIG_IDF_TARGET_${chip}=1
    FREEINK_DEVICE_X3=$<STREQUAL:${chip},ESP32C3>)
  target_link_libraries(${target} PRIVATE crosspoint_test_common)
  target_include_directories(${target} BEFORE PRIVATE ../build_scratch/stubs stubs ../clipping_store/stubs
    ../library_builder/stubs ${REPO_ROOT}/test ${REPO_ROOT}/test/reader_lifecycle ${REPO_ROOT}/src
    ${REPO_ROOT}/lib/Memory ${REPO_ROOT}/lib/Serialization ${REPO_ROOT}/lib/Utf8 ${XP_TEST_ARDUINOJSON_SRC})
  add_test(NAME clipping_sync_${chip} COMMAND ${target})
endforeach()
