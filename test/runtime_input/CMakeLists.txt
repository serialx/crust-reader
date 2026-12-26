add_test(NAME runtime_input_native COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/native.py)
include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
xp_rust_test(runtime_input_shipping ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml
  DOCS ARGS --offline)
add_test(NAME runtime_input_mapping COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/mapping.py)
