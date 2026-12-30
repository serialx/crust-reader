find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME home_app_resources COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/app1/compare.py)
add_test(NAME home_ui_cpp_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_oracle.py)
add_test(NAME home_ui_input_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/input_oracle.py)
add_test(NAME home_ui_theme_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/theme_oracle.py)
add_test(NAME home_ui_cache_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/cache_oracle.py)
set(home_test_target ${CMAKE_CURRENT_BINARY_DIR}/rust-bins)
add_custom_target(home_test_bins ALL
  COMMAND ${XP_FFI_CARGO} build --offline --locked --manifest-path ${CMAKE_CURRENT_SOURCE_DIR}/rust/Cargo.toml
    --target-dir ${home_test_target} --bins
  WORKING_DIRECTORY ${REPO_ROOT}/rust VERBATIM)
add_test(NAME home_ui_rust_differential COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/differential_oracle.py)
add_test(NAME home_ui_grid_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/grid_oracle.py)
add_test(NAME home_ui_tabs_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/tabs_oracle.py)
add_test(NAME home_ui_touch_goldens COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/touch_oracle.py)

add_test(NAME home_ui_facade_routes COMMAND ${CMAKE_COMMAND} -E env
  "CARGO_TARGET_DIR=${CMAKE_BINARY_DIR}/rust-test-target"
  "XP_FFI_HOST_ARCHIVE=${XP_FFI_HOST_ARCHIVE}"
  ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/facade_oracle.py)

include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
xp_rust_test(home_app_owners ${CMAKE_CURRENT_SOURCE_DIR}/app_owner/Cargo.toml
  DOCS ARGS --locked)

add_test(NAME home_app_factory COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/app_bridge.py ${XP_FFI_HOST_ARCHIVE} factory)
add_test(NAME app_result_slots COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/app_bridge.py ${XP_FFI_HOST_ARCHIVE} results)

if(COMMAND xp_test_lanes)
  xp_test_lanes(HISTORICAL home_ui_input_goldens home_ui_theme_goldens home_ui_cache_goldens home_ui_grid_goldens home_ui_tabs_goldens home_ui_touch_goldens)
endif()

set_property(TEST home_ui_rust_differential APPEND PROPERTY ENVIRONMENT "XP_HOME_TEST_BINS=${home_test_target}/debug")
