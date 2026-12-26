# Link small, independent host crates so the reference never uses the candidate archive.
set(ffi ${REPO_ROOT}/rust/crates/xp-ffi)
set(ui ${REPO_ROOT}/rust/crates/xp-ui/src)
set(act ${REPO_ROOT}/src/activities)
include(../viewer_cover/Live.cmake)
set(live_inputs ${cover_inputs} Copy.rs ${ffi}/src/page_render/images.rs
  ${REPO_ROOT}/src/main.cpp ${REPO_ROOT}/src/util/ScreenshotInfo.h
  ${REPO_ROOT}/src/CrossPointSettings.cpp ${REPO_ROOT}/lib/KOReaderSync/KOReaderCredentialStore.cpp
  ${REPO_ROOT}/src/OpdsServerStore.cpp ${REPO_ROOT}/src/OpdsTokenStore.cpp
  ${act}/ActivityManager.cpp ${act}/ActivityManager.h ${act}/Activity.cpp ${act}/Activity.h
  ${act}/RenderLock.h ${act}/RustActivityAdapter.cpp ${act}/RustActivityAdapter.h
  ${act}/settings/SettingsSection.h
  ${REPO_ROOT}/lib/Serialization/PersistableStore.h ${REPO_ROOT}/lib/Serialization/PersistableStore.cpp
  ${ffi}/src/settings.rs ${ffi}/src/app/mod.rs ${ffi}/src/app/driver.rs
  ${ui}/app/mod.rs ${ui}/model.rs ${ui}/runtime.rs ${ui}/runtime_ffi.rs)
file(GLOB frozen CONFIGURE_DEPENDS frozen/*.txt)
set(reference_inputs ${frozen} SHA256SUMS)
set(planted_inputs ${reference_inputs})

foreach(kind reference live planted)
  set(dir ${CMAKE_CURRENT_BINARY_DIR}/${kind})
  set(archive ${dir}/libnavigation.a)
  set(cover_flags)
  if(kind STREQUAL "live")
    set(cover_flags --cfg live_cover)
  endif()
  add_custom_command(OUTPUT ${archive}
    COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/prepare.py ${kind} ${dir}
    COMMAND ${XP_FFI_RUSTC} --edition=2021 --crate-name end_navigation --crate-type staticlib ${cover_flags}
            -Cpanic=abort -Ccodegen-units=1 ${dir}/lib.rs -o ${archive}
    DEPENDS prepare.py Navigation.rs Split.rs ${${kind}_inputs}
    VERBATIM)
  add_custom_target(end_${kind}_sources DEPENDS ${archive})
  foreach(profile end end_vector)
    set(exe ${profile}_${kind})
    add_executable(${exe} Driver.cpp)
    add_dependencies(${exe} end_${kind}_sources)
    target_include_directories(${exe} BEFORE PRIVATE ${dir} ${ffi}/include)
    target_link_libraries(${exe} PRIVATE ${archive} ${CMAKE_DL_LIBS})
    if(profile STREQUAL "end_vector")
      target_compile_definitions(${exe} PRIVATE CROSSPOINT_VECTOR_FONTS=1 configNUM_CORES=2)
    endif()
  endforeach()
endforeach()
add_custom_target(end_oracles DEPENDS end_reference end_live end_planted
  end_vector_reference end_vector_live end_vector_planted)

foreach(suite setup route reentry vector)
  set(prefix end)
  if(suite STREQUAL "vector")
    set(prefix end_vector)
  endif()
  add_test(NAME endt_${suite} COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/compare.py
    ${suite} $<TARGET_FILE:${prefix}_reference> $<TARGET_FILE:${prefix}_live> $<TARGET_FILE:${prefix}_planted>)
  set_tests_properties(endt_${suite} PROPERTIES TIMEOUT 60)
endforeach()
