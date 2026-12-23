# Compile through ccache when it is available, by the rule of
# scripts/compiler_cache.py: CRUST_CCACHE names a binary or is 0 for no cache.
# CCACHE_BASEDIR makes objects reusable between work trees. __FILE__ is then
# relative to the build directory in every tree.
set(choice "$ENV{CRUST_CCACHE}")
unset(ccache)
if(NOT choice STREQUAL "0")
  if(choice)
    find_program(ccache NAMES "${choice}" NO_CACHE REQUIRED)
  else()
    find_program(ccache NAMES ccache NO_CACHE)
  endif()
endif()
if(ccache)
  get_filename_component(base "${CMAKE_CURRENT_LIST_DIR}/../.." ABSOLUTE)
  foreach(language C CXX)
    set(CMAKE_${language}_COMPILER_LAUNCHER "${CMAKE_COMMAND}" -E env
      "CCACHE_BASEDIR=${base}" CCACHE_COMPILERCHECK=content "${ccache}")
  endforeach()
  message(STATUS "Compiler cache: ${ccache}")
endif()
