# Dictionary band owners are excluded from the standard app-test archive.
set(retained_dir ${CMAKE_CURRENT_BINARY_DIR}/retained)
set(retained_archive ${retained_dir}/rust/target/${XP_FFI_HOST_TRIPLE}/release/libxp_ffi.a)
add_custom_target(retained_archive_build
  COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/retained/host.py ${REPO_ROOT} ${retained_dir}
  COMMAND ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MFLAGS --unset=CARGO_MAKEFLAGS
    CARGO_TARGET_DIR=${retained_dir}/rust/target ${XP_FFI_HOST_PROFILE} ${XP_FFI_CARGO} build
    --manifest-path ${retained_dir}/rust/Cargo.toml -p xp-ffi --release --locked
    --target ${XP_FFI_HOST_TRIPLE} --features "chapter-test,app-test,sd-font-catalog,display-uc8253"
    ${XP_FFI_HOST_CARGO_ARGS}
  BYPRODUCTS ${retained_archive} ${retained_dir}/owners.inc VERBATIM)
# freeze_title allocates Rust ink after each draw, outside the SDK label replay.
set(retained_text ${PREPARED_TEXT_SOURCES})
list(REMOVE_ITEM retained_text ${INSTRUMENTED}/PreparedScreenText.cpp)
add_executable(RetainedGlyphs retained/RetainedGlyphs.cpp SdGlyphGuard.cpp ${TEXT_GOLDEN_SOURCES}
  ${retained_text} ${REPO_ROOT}/lib/GfxRenderer/PreparedScreenText.cpp
  ${INSTRUMENTED}/RustUiRenderer.cpp ${REPO_ROOT}/freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp
  ${CMAKE_CURRENT_BINARY_DIR}/clock_methods.inc $<TARGET_PROPERTY:xp_ffi_host,INTERFACE_SOURCES>)
use_golden_fonts(RetainedGlyphs retained/RetainedGlyphs.cpp)
add_dependencies(RetainedGlyphs retained_archive_build xp_ffi_host_i18n)
target_include_directories(RetainedGlyphs PRIVATE ${retained_dir} $<TARGET_PROPERTY:HomeListBands,INCLUDE_DIRECTORIES>)
target_compile_definitions(RetainedGlyphs PRIVATE RETAINED_GLYPHS $<TARGET_PROPERTY:HomeListBands,COMPILE_DEFINITIONS>)
target_compile_options(RetainedGlyphs PRIVATE $<TARGET_PROPERTY:HomeListBands,COMPILE_OPTIONS>)
target_link_options(RetainedGlyphs PRIVATE $<TARGET_PROPERTY:HomeListBands,LINK_OPTIONS>)
target_link_libraries(RetainedGlyphs PRIVATE ${retained_archive})
foreach(producer Image ImageTall Lookup LookupReader Definition DefinitionReader)
  add_test(NAME SdGlyph${producer}Retained COMMAND ${Python3_EXECUTABLE}
    ${CMAKE_CURRENT_SOURCE_DIR}/retained/strict.py $<TARGET_FILE:RetainedGlyphs> ${producer})
endforeach()
add_test(NAME ViewerPng COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_CURRENT_SOURCE_DIR}/retained/viewer_png.py $<TARGET_FILE:RetainedGlyphs>)
