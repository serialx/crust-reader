find_package(Python3 REQUIRED COMPONENTS Interpreter)

include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/xp_ffi_host.cmake)
add_executable(boot_ui_abi abi.cpp)
target_link_libraries(boot_ui_abi PRIVATE xp_ffi_host)
target_compile_options(boot_ui_abi PRIVATE -UNDEBUG)
add_test(NAME boot_ui_abi COMMAND boot_ui_abi)

add_test(NAME sleep_art
  COMMAND ${XP_FFI_CARGO} test --offline --locked -p xp-ffi --features display-uc8253 --test sleep_art
    --target-dir ${CMAKE_CURRENT_BINARY_DIR}/sleep-art
  WORKING_DIRECTORY ${REPO_ROOT}/rust)
