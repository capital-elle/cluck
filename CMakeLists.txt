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

# bdwgc (the Boehm-Demers-Weiser garbage collector, "libgc") has no static
# archive in most distro package managers (e.g. Arch's `gc` package ships
# only libgc.so), so build it from source as a static library instead of
# depending on a system-installed libgc.a.
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(build_tests OFF CACHE BOOL "" FORCE)
set(build_cord OFF CACHE BOOL "" FORCE)
set(enable_docs OFF CACHE BOOL "" FORCE)

FetchContent_Declare(
  bdwgc
  GIT_REPOSITORY https://github.com/ivmai/bdwgc.git
  GIT_TAG v8.2.12
)
FetchContent_MakeAvailable(bdwgc)

add_library(cluck
    src/array.cpp
)
target_link_libraries(cluck gc)

enable_testing()
add_executable(array_tests src/array_test.cpp)
target_link_libraries(array_tests GTest::gtest_main cluck)

include(GoogleTest)
gtest_discover_tests(array_tests)