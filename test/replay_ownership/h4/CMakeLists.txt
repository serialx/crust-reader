foreach(x3 0 1)
  set(target replay_loans_x3_${x3})
  set(archive ${CMAKE_CURRENT_BINARY_DIR}/lib${target}.a)
  set(flags)
  if(x3)
    list(APPEND flags --cfg x3)
  endif()
  add_custom_command(OUTPUT ${archive}
    COMMAND ${XP_FFI_RUSTC} --edition=2021 --crate-type=staticlib -C panic=abort
      ${flags} ${CMAKE_CURRENT_SOURCE_DIR}/probe.rs -o ${archive}
    DEPENDS probe.rs loans.rs VERBATIM)
  add_executable(${target} Loans.cpp ${archive})
  target_include_directories(${target} PRIVATE ${REPO_ROOT}/lib/GfxRenderer ${REPO_ROOT}/rust/crates/xp-ffi/include)
  target_compile_definitions(${target} PRIVATE FREEINK_DEVICE_X3=${x3})
  target_link_libraries(${target} PRIVATE ${archive} ${CMAKE_DL_LIBS})
  add_test(NAME ${target} COMMAND ${target})
endforeach()
