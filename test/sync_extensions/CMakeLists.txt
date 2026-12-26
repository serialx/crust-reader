add_executable(SyncExtensionsTest SyncExtensionsTest.cpp
  legacy/ReadingSessionLog.cpp
  ${REPO_ROOT}/src/sync/BookmarkSync.cpp
  ${REPO_ROOT}/src/sync/SyncEngine.cpp
  ${REPO_ROOT}/src/sync/SyncOnSleep.cpp
  ${REPO_ROOT}/lib/KOReaderSync/KOReaderSyncClient.cpp
  ${REPO_ROOT}/src/util/BookmarkUtil.cpp
  ${REPO_ROOT}/src/sync/SyncRequest.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp)
target_include_directories(SyncExtensionsTest BEFORE PRIVATE stubs ../clipping_sync/stubs ../library_builder/stubs
  ../clipping_store/stubs ${REPO_ROOT}/src ${REPO_ROOT}/lib/KOReaderSync ${REPO_ROOT}/lib/Utf8 ${XP_TEST_ARDUINOJSON_SRC})
target_link_libraries(SyncExtensionsTest PRIVATE crosspoint_test_common)
target_compile_definitions(SyncExtensionsTest PRIVATE CONFIG_IDF_TARGET_ESP32C3=1)
target_compile_options(SyncExtensionsTest PRIVATE -UNDEBUG)
add_test(NAME SyncExtensionsTest COMMAND SyncExtensionsTest)

set_source_files_properties(legacy/ReadingSessionLog.cpp PROPERTIES
  COMPILE_DEFINITIONS "readingSessionLog=legacy;xp_reader_clock=legacy_clock;xp_reader_history=legacy_history"
  INCLUDE_DIRECTORIES "${REPO_ROOT}/src/sync")

add_test(NAME SyncPhysicalEffects
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/freeze/run.py
          ${XP_FFI_HOST_ARCHIVE} ${CMAKE_CURRENT_BINARY_DIR}/physical)
