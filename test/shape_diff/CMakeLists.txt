include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
find_program(SHAPE_DIFF_CARGO cargo REQUIRED)
set(cxx "${CMAKE_CXX_COMPILER} ${CMAKE_CXX_COMPILER_ARG1}")
xp_rust_test(ShapeDiff ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml
  CARGO "${CMAKE_COMMAND};-E;env;CXX=${cxx};${SHAPE_DIFF_CARGO}" ARGS --offline --locked)
xp_rust_test(ShapeDiffTwoLevels ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml
  CARGO "${CMAKE_COMMAND};-E;env;CXX=${cxx};${SHAPE_DIFF_CARGO}"
  ARGS --offline --locked --features two-level-nesting)

find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ShapeNoPanic COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/no_panic.py)
