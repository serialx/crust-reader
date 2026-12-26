add_executable(HtmlToPlainTextTest
  HtmlToPlainTextTest.cpp
  ${REPO_ROOT}/src/util/HtmlToPlainText.cpp
  ${REPO_ROOT}/lib/Epub/Epub/htmlEntities.cpp
)

target_include_directories(HtmlToPlainTextTest PRIVATE
  ${REPO_ROOT}/src/util
  ${REPO_ROOT}/lib/Epub
)

target_link_libraries(HtmlToPlainTextTest PRIVATE
  crosspoint_test_common
  GTest::gtest_main
)

gtest_discover_tests(HtmlToPlainTextTest)

add_executable(DictionaryPlainParity ../dictionary_engine/plain.cpp
  ${REPO_ROOT}/lib/Epub/Epub/htmlEntities.cpp)
target_include_directories(DictionaryPlainParity PRIVATE ${REPO_ROOT}/src/util ${REPO_ROOT}/lib/Epub)
target_link_libraries(DictionaryPlainParity PRIVATE crosspoint_test_common)
target_compile_options(DictionaryPlainParity PRIVATE -UNDEBUG)
add_test(NAME DictionaryPlainParity COMMAND ${Python3_EXECUTABLE}
  ${REPO_ROOT}/test/dictionary_engine/public.py $<TARGET_FILE:DictionaryPlainParity>)
