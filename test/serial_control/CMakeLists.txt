add_executable(SerialInputTest input.cpp)
target_include_directories(SerialInputTest PRIVATE ${REPO_ROOT}/lib/SerialInput)
add_test(NAME serial_control_input COMMAND SerialInputTest)
add_test(NAME serial_control_monitor
  COMMAND ${Python3_EXECUTABLE} -m unittest discover -s ${REPO_ROOT}/scripts/tests -v)
