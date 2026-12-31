# Folder lists and lookups past a leftover long-name entry: the firmware's patched SdFat on a card in memory.
# The second build leaves the two name patches out. It proves that the cases fail without them
# and that both builds write the same sectors to a clean card.
include(FetchContent)
FetchContent_Declare(sdfat_names_source
  GIT_REPOSITORY https://github.com/greiman/SdFat.git
  GIT_TAG cda057318bec196183d4cc92b01bc1dd64bbfb02 # 2.3.1, the same bytes as the registry package
  GIT_SHALLOW FALSE
  SOURCE_SUBDIR host-source-only)
FetchContent_MakeAvailable(sdfat_names_source)

file(GLOB SDFAT_NAME_PATCHES CONFIGURE_DEPENDS ${REPO_ROOT}/scripts/sdfat_patches/*.patch)
file(GLOB SDFAT_SOURCES RELATIVE ${sdfat_names_source_SOURCE_DIR}
  ${sdfat_names_source_SOURCE_DIR}/src/common/*.cpp ${sdfat_names_source_SOURCE_DIR}/src/FatLib/*.cpp
  ${sdfat_names_source_SOURCE_DIR}/src/ExFatLib/*.cpp ${sdfat_names_source_SOURCE_DIR}/src/FsLib/*.cpp)

function(add_sdfat_library target)
  set(project ${CMAKE_CURRENT_BINARY_DIR}/${target}_project)
  set(sdfat ${project}/.pio/libdeps/host/SdFat)
  list(TRANSFORM SDFAT_SOURCES PREPEND ${sdfat}/ OUTPUT_VARIABLE sources)
  set(without)
  if(ARGN)
    set(without --without ${ARGN})
  endif()
  add_custom_command(OUTPUT ${sources}
    COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/make_variant.py
      ${sdfat_names_source_SOURCE_DIR} ${REPO_ROOT} ${project} ${without}
    DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/make_variant.py ${REPO_ROOT}/scripts/patch_sdfat.py ${SDFAT_NAME_PATCHES}
    VERBATIM)
  add_library(${target}_sdfat STATIC ${sources})
  target_include_directories(${target}_sdfat SYSTEM PUBLIC ${sdfat}/src)
  target_compile_options(${target}_sdfat PRIVATE -w
    PUBLIC "SHELL:-include ${CMAKE_CURRENT_SOURCE_DIR}/host_arduino.h")
  # The last three are the firmware's flags (platformio.ini). The others replace Arduino and the SPI card.
  target_compile_definitions(${target}_sdfat PUBLIC ENABLE_ARDUINO_FEATURES=0 ENABLE_ARDUINO_SERIAL=0
    ENABLE_ARDUINO_STRING=0 SPI_DRIVER_SELECT=3 USE_BLOCK_DEVICE_INTERFACE=1
    USE_UTF8_LONG_NAMES=1 USE_SEPARATE_FAT_CACHE=1 DESTRUCTOR_CLOSES_FILE=1)
  # SdFat defaults new directory entries to January 1 of its compilation
  # year. Match scripts/git_branch.py, including the pre-FAT epoch.
  set_property(TARGET ${target}_sdfat PROPERTY CXX_COMPILER_LAUNCHER
    ${CMAKE_COMMAND} -E env SOURCE_DATE_EPOCH=0 ${CMAKE_CXX_COMPILER_LAUNCHER})
endfunction()

if(APPLE)
  add_sdfat_library(shipping)
  target_compile_definitions(shipping_sdfat PUBLIC USE_SPI_ARRAY_TRANSFER=1)
endif()

function(add_sdfat_names target)
  add_sdfat_library(${target} ${ARGN})
  add_executable(${target} SdFatNamesTest.cpp)
  target_link_libraries(${target} PRIVATE ${target}_sdfat crosspoint_test_common GTest::gtest_main)
  target_compile_options(${target} PRIVATE -UNDEBUG)
endfunction()

add_sdfat_names(SdFatNamesTest)
add_sdfat_names(SdFatNamesBefore
  0004-list-past-leftover-long-name.patch 0005-find-names-past-leftover-long-name.patch)
target_compile_definitions(SdFatNamesBefore PRIVATE SDFAT_NAMES_BEFORE)
gtest_discover_tests(SdFatNamesTest TEST_PREFIX "SdFatNamesPatched.")
gtest_discover_tests(SdFatNamesBefore TEST_PREFIX "SdFatNamesWithoutPatch.")
