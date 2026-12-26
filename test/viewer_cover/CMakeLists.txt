# One self-contained Rust caller and native viewer per side, no app-test fallback.
set(ffi ${REPO_ROOT}/rust/crates/xp-ffi/src)
set(gfx ${REPO_ROOT}/lib/GfxRenderer)
set(viewer ${ffi}/app/viewer)
include(Live.cmake)
set(live_sources ${cover_inputs} Live.rs
  ${REPO_ROOT}/src/activities/util/ViewerPhysical.cpp ${REPO_ROOT}/src/CrossPointSettings.h
  ${ffi}/../include/xp_viewer_physical.h ${gfx}/Bitmap.h ${gfx}/BitmapHelpers.h ${gfx}/BitmapHelpers.cpp
  ${gfx}/GfxRenderer.cpp ${gfx}/GfxRenderer.h ${REPO_ROOT}/lib/Memory/Memory.h
  ${REPO_ROOT}/lib/hal/HalStorage.cpp
  ${REPO_ROOT}/freeink-sdk/libs/hardware/SDCardManager/src/SDCardManager.cpp
  ${viewer}/cover.rs ${viewer}/device.rs ${viewer}/device/bands.rs
  ${ffi}/library/cache.rs ${ffi}/page_render/images.rs
  ${REPO_ROOT}/rust/crates/xp-core/src/image/cache.rs ${REPO_ROOT}/rust/crates/xp-core/src/image/mod.rs)
file(GLOB reference_sources CONFIGURE_DEPENDS frozen/*.txt)
set(planted_sources ${reference_sources})

foreach(side reference live planted)
  set(dir ${CMAKE_CURRENT_BINARY_DIR}/${side})
  set(lib ${dir}/libcaller.a)
  set(headers)
  foreach(part viewer abi modes orientation screen bitmap array sd hal)
    list(APPEND headers ${dir}/${part}.inc)
  endforeach()
  if(side STREQUAL "live")
    list(APPEND headers ${dir}/loans.inc)
  endif()
  add_custom_command(OUTPUT ${lib} BYPRODUCTS ${headers}
    COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/prepare.py ${side} ${dir}
    COMMAND ${XP_FFI_RUSTC} --edition=2021 --crate-type=staticlib --crate-name=cover_probe
            -Cpanic=abort -Ccodegen-units=1 ${dir}/lib.rs -o ${lib}
    DEPENDS prepare.py Caller.rs ${${side}_sources} VERBATIM)
  add_custom_target(sview_${side}_sources DEPENDS ${lib})
  add_executable(sview_${side} Driver.cpp)
  add_dependencies(sview_${side} sview_${side}_sources)
  target_include_directories(sview_${side} BEFORE PRIVATE ${dir})
  target_link_libraries(sview_${side} PRIVATE ${lib} ${CMAKE_DL_LIBS})
endforeach()
add_custom_target(sview_oracles DEPENDS sview_reference sview_live sview_planted)
foreach(suite fit copy convert)
  add_test(NAME sview_${suite} COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/compare.py
    ${suite} $<TARGET_FILE:sview_reference> $<TARGET_FILE:sview_live> $<TARGET_FILE:sview_planted>)
  set_tests_properties(sview_${suite} PROPERTIES TIMEOUT 60)
endforeach()
