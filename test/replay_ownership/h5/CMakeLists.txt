set(list_source ${REPO_ROOT}/test/replay_ownership/reference/recorder/components/ListBandPresentation)
add_custom_command(OUTPUT native.inc
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/extract.py
  DEPENDS extract.py ${list_source}.h ${list_source}.cpp ${REPO_ROOT}/src/components/UiPlanMetrics.h
    ${REPO_ROOT}/test/reader_lifecycle/test_popup_resource.py VERBATIM)
add_custom_command(OUTPUT collector.o
  COMMAND ${XP_FFI_RUSTC} --edition=2021 --crate-type=lib --emit=obj -O -C panic=abort
    --cfg x3 ${CMAKE_CURRENT_SOURCE_DIR}/collector.rs -o collector.o
  DEPENDS collector.rs ../h4/loans.rs ${REPO_ROOT}/rust/crates/xp-ui/src/scene.rs VERBATIM)
add_executable(replay_collector Collector.cpp collector.o native.inc)
target_include_directories(replay_collector PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${REPO_ROOT}/lib/GfxRenderer)
target_compile_definitions(replay_collector PRIVATE FREEINK_DEVICE_X3=1)
target_link_libraries(replay_collector PRIVATE xp_ffi_host)
add_test(NAME replay_collector COMMAND replay_collector)
