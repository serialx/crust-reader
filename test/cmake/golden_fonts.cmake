# Keep the inputs of historical pixel, layout and measurement oracles fixed.
# Only the translation unit that registers the fonts sees the fixture headers.
function(use_golden_fonts target source)
  set(directory "${CMAKE_BINARY_DIR}/golden-fonts")
  if(NOT TARGET GoldenFonts)
    find_package(Python3 REQUIRED COMPONENTS Interpreter)
    set(script "${REPO_ROOT}/test/golden_fonts.py")
    set(header "${directory}/BuiltinFontsShared.generated.h")
    file(GLOB faces CONFIGURE_DEPENDS "${REPO_ROOT}/lib/EpdFont/builtinFonts/*.h")
    add_custom_command(OUTPUT "${header}" "${directory}/builtinFonts/all.h"
      "${directory}/current/BuiltinFontsShared.generated.h"
      COMMAND ${Python3_EXECUTABLE} "${script}" "${directory}"
      DEPENDS "${script}" ${faces} ${REPO_ROOT}/lib/EpdFont/scripts/share_builtin_tables.py
              ${REPO_ROOT}/lib/EpdFont/scripts/train.rs
      VERBATIM)
    add_custom_target(GoldenFonts DEPENDS "${header}")
  endif()
  add_dependencies(${target} GoldenFonts)
  set_property(SOURCE "${source}" APPEND PROPERTY INCLUDE_DIRECTORIES "${directory}")
endfunction()
