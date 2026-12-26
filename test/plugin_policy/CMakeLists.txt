find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME plugin_policy_oracle COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/oracle --archive ${XP_FFI_HOST_ARCHIVE}
  --json-include ${XP_TEST_ARDUINOJSON_SRC})
add_test(NAME plugin_policy_json_faults COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/json-faults --archive ${XP_FFI_HOST_ARCHIVE} --json-faults
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_policy_token_lifetime COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/token-lifetime --archive ${XP_FFI_HOST_ARCHIVE} --token-lifetime
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_policy_contract COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/contract --archive ${XP_FFI_HOST_ARCHIVE} --contract
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_policy_token_paths COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/token-paths --archive ${XP_FFI_HOST_ARCHIVE} --token-paths --asan
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_reader_events COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/reader_events.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/reader-events --archive ${XP_FFI_HOST_ARCHIVE}
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_url_encoding COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/encoding --archive ${XP_FFI_HOST_ARCHIVE} --encoding
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_event_metadata COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/metadata --archive ${XP_FFI_HOST_ARCHIVE} --metadata
  --json-include ${XP_TEST_ARDUINOJSON_SRC})

add_test(NAME plugin_scan_transcript COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/scan/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/scan --archive ${XP_FFI_HOST_ARCHIVE})
add_test(NAME plugin_edge_transcript COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/edges/run.py
  --build ${CMAKE_CURRENT_BINARY_DIR}/edges --archive ${XP_FFI_HOST_ARCHIVE})
