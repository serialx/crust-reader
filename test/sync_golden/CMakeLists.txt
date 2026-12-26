if(APPLE OR CMAKE_SYSTEM_NAME STREQUAL "Linux")
  set(SYNC_JSON_DIR "${XP_TEST_ARDUINOJSON_SRC}" CACHE PATH "ArduinoJson headers for sync oracle")
  if(EXISTS "${SYNC_JSON_DIR}/ArduinoJson.h")
    add_executable(SyncOracle Oracle.cpp Wire.cpp
      ${REPO_ROOT}/test/sync_golden/legacy/ChapterXPathResolver.cpp
      ${REPO_ROOT}/lib/KOReaderSync/KOReaderCredentialStore.cpp
      ${REPO_ROOT}/test/sync_golden/legacy/KOReaderDocumentId.cpp
      ${REPO_ROOT}/lib/KOReaderSync/KOReaderSyncClient.cpp
      ${REPO_ROOT}/test/sync_golden/legacy/ProgressMapper.cpp
      ${REPO_ROOT}/test/sync_golden/legacy/ProgressComparison.cpp
      ${REPO_ROOT}/lib/Utf8/Utf8.cpp
      ${REPO_ROOT}/lib/Epub/Epub/htmlEntities.cpp
      ${REPO_ROOT}/lib/expat/ExpatErrors.cpp)
    if(NOT APPLE)
      target_sources(SyncOracle PRIVATE ${REPO_ROOT}/freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c)
    endif()
    target_include_directories(SyncOracle PRIVATE stubs ${SYNC_JSON_DIR}
      ${REPO_ROOT}/lib/KOReaderSync ${REPO_ROOT}/lib/Epub ${REPO_ROOT}/lib/Utf8
      ${REPO_ROOT}/lib/HttpHeader ${REPO_ROOT}/lib/expat)
    target_compile_options(SyncOracle PRIVATE -Wno-deprecated-declarations)
    target_link_libraries(SyncOracle PRIVATE crosspoint_test_common)
    add_executable(SyncReverseOracle ReverseOracle.cpp
      ${REPO_ROOT}/test/sync_golden/legacy/ProgressMapper.cpp
      ${REPO_ROOT}/test/sync_golden/legacy/ChapterXPathResolver.cpp
      ${REPO_ROOT}/lib/Utf8/Utf8.cpp
      ${REPO_ROOT}/lib/Epub/Epub/htmlEntities.cpp
      ${REPO_ROOT}/lib/expat/ExpatErrors.cpp)
    target_include_directories(SyncReverseOracle PRIVATE stubs
      ${REPO_ROOT}/lib/KOReaderSync ${REPO_ROOT}/lib/Epub ${REPO_ROOT}/lib/Utf8 ${REPO_ROOT}/lib/expat)
    target_link_libraries(SyncReverseOracle PRIVATE crosspoint_test_common)
    add_test(NAME SyncReverseGoldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/reverse_oracle.py $<TARGET_FILE:SyncReverseOracle>)
    add_test(NAME SyncJsonWire COMMAND SyncOracle --wire)
    add_test(NAME SyncGoldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py $<TARGET_FILE:SyncOracle>)
  endif()
endif()

if(TARGET SyncOracle)
  set(net ${REPO_ROOT}/freeink-sdk/libs/network/SecureNet)
  foreach(probe SyncLegacy SyncCandidate)
    if(probe STREQUAL "SyncLegacy")
      set(client legacy/KOReaderSyncClient.cpp ${REPO_ROOT}/lib/KOReaderSync/KOReaderCredentialStore.cpp)
    else()
      set(client ${REPO_ROOT}/lib/KOReaderSync/KOReaderSyncClient.cpp ../sync_credentials/protocol/Account.cpp)
    endif()
    add_executable(${probe} loopback/Probe.cpp ${client} ${net}/src/SecureClient.cpp)
    target_include_directories(${probe} BEFORE PRIVATE loopback ${net}/include stubs
      ../tls_wire/host ${SYNC_JSON_DIR} ${REPO_ROOT}/lib/KOReaderSync ${REPO_ROOT}/lib/HttpHeader)
    target_compile_options(${probe} PRIVATE -Wno-deprecated-declarations)
    target_link_libraries(${probe} PRIVATE crosspoint_test_common)
    if(NOT APPLE)
      target_sources(${probe} PRIVATE ${REPO_ROOT}/freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c)
    endif()
  endforeach()
  target_include_directories(SyncCandidate BEFORE PRIVATE ../sync_credentials/protocol)
  add_test(NAME SyncLoopback COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/loopback/compare.py
    $<TARGET_FILE:SyncLegacy> $<TARGET_FILE:SyncCandidate>)
endif()

if(TARGET SyncOracle)
  add_executable(SyncCredentialFreeze ../sync_credentials/Freeze.cpp ../sync_credentials/Reference.cpp)
  target_include_directories(SyncCredentialFreeze PRIVATE stubs ${SYNC_JSON_DIR}
    ${REPO_ROOT}/lib/KOReaderSync ${REPO_ROOT}/lib/HttpHeader)
  target_compile_options(SyncCredentialFreeze PRIVATE -UNDEBUG -Wno-deprecated-declarations)
  target_link_libraries(SyncCredentialFreeze PRIVATE crosspoint_test_common)
  if(NOT APPLE)
    target_sources(SyncCredentialFreeze PRIVATE ${REPO_ROOT}/freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c)
  endif()
  add_test(NAME SyncCredentialFreeze COMMAND SyncCredentialFreeze)
endif()
