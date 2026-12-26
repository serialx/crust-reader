include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
xp_rust_test(runtime_direct_ble ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml
  DOCS ARGS --offline --locked)
add_test(NAME runtime_ble_native_phases
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/native.py)
add_test(NAME runtime_ble_services
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/services.py)
