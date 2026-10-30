cmake_minimum_required(VERSION 3.5)
project(cluck_std_lib LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 14)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

include(FetchContent)

FetchContent_Declare(
  googletest
  URL https://github.com/google/googletest/archive/03597a01ee50ed33e9dfd640b249b4be3799d395.zip
)
FetchContent_MakeAvailable(googletest)

add_library(cluck
    src/array.cpp
)
target_link_libraries(cluck "libgc.a")

enable_testing()
add_executable(array_tests src/array_test.cpp)
target_link_libraries(array_tests GTest::gtest_main cluck)

include(GoogleTest)
gtest_discover_tests(array_tests)

add_test(NAME array_runtime_symbols
  COMMAND ${CMAKE_COMMAND} "-DNM=${CMAKE_NM}" "-DLIBRARY=$<TARGET_FILE:cluck>"
          -P ${CMAKE_CURRENT_SOURCE_DIR}/tests/check_array_symbols.cmake)
