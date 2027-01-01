find_package(Python3 REQUIRED COMPONENTS Interpreter)
set(dictionary_target ${CMAKE_CURRENT_BINARY_DIR}/examples)
add_custom_target(dictionary_test_examples ALL
  COMMAND ${XP_FFI_CARGO} build --locked --manifest-path ${REPO_ROOT}/rust/Cargo.toml -p xp-ui
    --target-dir ${dictionary_target} --lib --example dictionary_geometry --example dictionary_paint
  VERBATIM)
add_test(NAME dictionary_ui_geometry COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/oracle.py
  --binary ${dictionary_target}/debug/examples/dictionary_geometry)
add_test(NAME dictionary_ui_selection_pixels COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/paint_oracle.py
  --binary ${dictionary_target}/debug/examples/dictionary_paint)
add_test(NAME popup_recording COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/popup_recording.py
  ${dictionary_target}/debug)
add_test(NAME replay_row_trace COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/replay_ownership/h2/trace.py
  ${dictionary_target}/debug)
add_test(NAME replay_ownership_koreader COMMAND ${Python3_EXECUTABLE} ${REPO_ROOT}/test/replay_ownership/p09/check.py
  ${dictionary_target}/debug)
add_test(NAME replay_ownership_reader_actions COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/replay_ownership/p19/check.py ${dictionary_target}/debug --faults)
set_property(TEST dictionary_ui_geometry dictionary_ui_selection_pixels popup_recording replay_row_trace
  replay_ownership_koreader replay_ownership_reader_actions APPEND PROPERTY LABELS build:dictionary_test_examples)
