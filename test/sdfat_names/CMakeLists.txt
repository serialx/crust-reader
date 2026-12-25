# Folder lists and lookups past a leftover long-name entry: the firmware's patched SdFat on a card in memory.
# The other builds leave name patches out. They prove that the cases fail without them
# and that all builds write the same sectors to a clean card.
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

function(add_sdfat_names target)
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
  add_executable(${target} SdFatNamesTest.cpp)
  target_link_libraries(${target} PRIVATE ${target}_sdfat crosspoint_test_common GTest::gtest_main)
  target_compile_options(${target} PRIVATE -UNDEBUG)
endfunction()

add_sdfat_names(SdFatNamesTest)
add_sdfat_names(SdFatNamesBefore
  0004-list-past-leftover-long-name.patch 0005-find-names-past-leftover-long-name.patch
  0006-find-names-directly-behind-leftover.patch)
target_compile_definitions(SdFatNamesBefore PRIVATE SDFAT_NAMES_BEFORE)
gtest_discover_tests(SdFatNamesTest TEST_PREFIX "SdFatNamesPatched.")
gtest_discover_tests(SdFatNamesBefore TEST_PREFIX "SdFatNamesWithoutPatch.")

add_sdfat_names(SdFatNamesNoRestart 0006-find-names-directly-behind-leftover.patch)
target_compile_definitions(SdFatNamesNoRestart PRIVATE SDFAT_NAMES_WITHOUT_RESTART)
gtest_discover_tests(SdFatNamesNoRestart TEST_PREFIX "SdFatNamesWithoutRestart.")
