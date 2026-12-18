add_executable(SyncExtensionsTest SyncExtensionsTest.cpp
  ${REPO_ROOT}/src/sync/BookmarkSync.cpp
  ${REPO_ROOT}/src/sync/SyncEngine.cpp
  ${REPO_ROOT}/src/sync/SyncOnSleep.cpp
  ${REPO_ROOT}/lib/KOReaderSync/KOReaderSyncClient.cpp
  ${REPO_ROOT}/src/util/BookmarkUtil.cpp
  ${REPO_ROOT}/src/sync/ReadingSessionLog.cpp
  ${REPO_ROOT}/src/sync/SyncRequest.cpp
  ${REPO_ROOT}/lib/Utf8/Utf8.cpp)
target_include_directories(SyncExtensionsTest BEFORE PRIVATE stubs ../clipping_sync/stubs ../library_builder/stubs
  ../clipping_store/stubs ${REPO_ROOT}/src ${REPO_ROOT}/lib/KOReaderSync ${REPO_ROOT}/lib/Utf8 ${XP_TEST_ARDUINOJSON_SRC})
target_link_libraries(SyncExtensionsTest PRIVATE crosspoint_test_common)
target_compile_definitions(SyncExtensionsTest PRIVATE CONFIG_IDF_TARGET_ESP32C3=1)
target_compile_options(SyncExtensionsTest PRIVATE -UNDEBUG)
add_test(NAME SyncExtensionsTest COMMAND SyncExtensionsTest)
