# List only external definitions. Mach-O prefixes C names with an underscore.
set(expected fixture_list_view)
if(APPLE)
  set(expected _fixture_list_view)
endif()
execute_process(COMMAND "${NM}" -gUj "${OBJECT}"
  RESULT_VARIABLE status OUTPUT_VARIABLE symbols OUTPUT_STRIP_TRAILING_WHITESPACE)
if(NOT status EQUAL 0 OR NOT symbols STREQUAL expected)
  message(FATAL_ERROR "Expected only ${expected} in ${OBJECT}, found:\n${symbols}")
endif()

if(NOT APPLE)
  set(ENV{LC_ALL} C)
  execute_process(COMMAND "${READELF}" --section-groups "${OBJECT}"
    RESULT_VARIABLE status OUTPUT_VARIABLE groups)
  string(STRIP "${groups}" groups)
  if(NOT status EQUAL 0 OR NOT groups STREQUAL "There are no section groups in this file.")
    message(FATAL_ERROR "Expected no section groups in ${OBJECT}, found:\n${groups}")
  endif()
endif()
