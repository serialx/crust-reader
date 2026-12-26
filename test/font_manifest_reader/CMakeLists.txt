find_package(Python3 REQUIRED COMPONENTS Interpreter)
add_library(ManifestFileFixture OBJECT FontManifestReaderTest.cpp)
target_include_directories(ManifestFileFixture PRIVATE
  ${REPO_ROOT}
  ${REPO_ROOT}/rust/crates/xp-ffi/include
  ${REPO_ROOT}/src/activities/settings
  ${REPO_ROOT}/test/chapter_html_slim_parser/stubs
  ${REPO_ROOT}/lib/Memory
)
target_compile_options(ManifestFileFixture PRIVATE -Wall -Wextra -pedantic)
set(queries ${CMAKE_CURRENT_BINARY_DIR}/manifest_queries)
add_custom_target(FontManifestReaderTest ALL
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/build.py
    ${XP_FFI_HOST_ARCHIVE} ${queries} $<TARGET_OBJECTS:ManifestFileFixture>
  DEPENDS ManifestFileFixture xp_ffi_host_build
  BYPRODUCTS ${queries} VERBATIM)
foreach(case IN ITEMS RevisitsOnlyRootFamiliesAcrossBufferBoundaries RejectsTruncatedArrayAfterValidFamily)
  add_test(NAME FontManifestReader.${case} COMMAND ${queries} ${case})
endforeach()
