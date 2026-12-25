include(${CMAKE_CURRENT_SOURCE_DIR}/../cmake/rust_test.cmake)
# The reference is built with the compiler of this CMake project.
string(STRIP "${CMAKE_CXX_COMPILER} ${CMAKE_CXX_COMPILER_ARG1}" cxx)
set(shape_diff_args --offline --locked --config "env.CXX='${cxx}'")
xp_rust_test(ShapeDiff ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml ARGS ${shape_diff_args})
xp_rust_test(ShapeDiffInternalMemory ${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml
  ARGS ${shape_diff_args} --features internal-memory)

find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_test(NAME ShapeNoPanic COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/no_panic.py)
