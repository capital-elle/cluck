# googletest 1.18.0 needs 3.16, and the documented `ctest --test-dir` needs
# 3.20. An older ctest ignores --test-dir and reports success after running no
# tests, so require 3.20 to fail at configure time instead.
cmake_minimum_required(VERSION 3.20)

# An in-source build mixes generated files, downloaded dependencies, and test
# discovery scripts with the source tree. Keep every build artifact in a
# disposable build directory instead.
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_BINARY_DIR)
  message(FATAL_ERROR
    "In-source builds are not supported. From the repository root, configure with:\n"
    "  cmake -S runtime -B runtime/build\n"
    "Then build and test with:\n"
    "  cmake --build runtime/build\n"
    "  ctest --test-dir runtime/build")
endif()

# Extracted archives should be timestamped at extraction, so that changing a
# dependency's URL actually rebuilds what depends on it.
if(POLICY CMP0135)
  cmake_policy(SET CMP0135 NEW)
endif()

project(cluck_std_lib LANGUAGES C CXX)

# googletest 1.18.0 requires C++17 or later, so this cannot go back below 17.
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
# Build against the standard proper rather than the GNU dialect extensions, so
# that a consumer compiling this library under -std=c++20 sees the same language.
set(CMAKE_CXX_EXTENSIONS OFF)

include(FetchContent)

FetchContent_Declare(
  googletest
  URL https://github.com/google/googletest/archive/refs/tags/v1.18.0.tar.gz
  # Verified against the tarball GitHub serves for the v1.18.0 tag. Recompute
  # with `sha256sum` when bumping the URL above, or the download will fail.
  URL_HASH SHA256=6e3191c1455468b3fc35a417fb565c1c5071aee1b7e7f85e30cf48a98d37d8b5
)
FetchContent_MakeAvailable(googletest)

FetchContent_Declare(
  bdwgc
  GIT_REPOSITORY https://github.com/ivmai/bdwgc.git
  GIT_TAG v8.2.12
)

# bdwgc (the Boehm-Demers-Weiser garbage collector, "libgc") has no static
# archive in most distro package managers (e.g. Arch's `gc` package ships
# only libgc.so), so build it from source as a static library instead of
# depending on a system-installed libgc.a. Keep its options local so they do
# not overwrite identically named cache entries belonging to a parent project.
function(add_bdwgc)
  set(CMAKE_POLICY_DEFAULT_CMP0077 NEW)
  set(BUILD_SHARED_LIBS OFF)
  set(build_tests OFF)
  set(build_cord OFF)
  set(enable_docs OFF)

  # Calling this inside the function is what keeps the options above local:
  # MakeAvailable adds the subdirectory, which inherits this function's scope
  # rather than the cache. The single-argument FetchContent_Populate this
  # replaces is deprecated as of CMake 3.30 and warns on 4.x.
  FetchContent_MakeAvailable(bdwgc)
endfunction()
add_bdwgc()

FetchContent_Declare(
  cctz
  URL https://codeload.github.com/google/cctz/tar.gz/refs/tags/v2.5
  URL_HASH SHA256=47d2d68e7cb5af3296dc7e69b0f4a765589f1b2f4af4b9c42e772414c428b421
)
function(add_cctz)
  set(CMAKE_POLICY_DEFAULT_CMP0077 NEW)
  set(BUILD_TESTING OFF)
  set(BUILD_TOOLS OFF)
  set(BUILD_EXAMPLES OFF)
  set(BUILD_SHARED_LIBS OFF)
  FetchContent_MakeAvailable(cctz)
  set_target_properties(cctz PROPERTIES POSITION_INDEPENDENT_CODE ON)
endfunction()
add_cctz()

# clu/abi.h, the compiler <-> native module contract, lives in the compiler's
# include directory, one level up in the same repository.
add_library(clu_abi_headers INTERFACE)
add_library(clu::abi ALIAS clu_abi_headers)
target_include_directories(clu_abi_headers SYSTEM INTERFACE
    "${CMAKE_CURRENT_SOURCE_DIR}/../include")

add_library(cluck
    src/any.cpp
    src/array.cpp
    src/clu_string.cpp
    src/date.cpp
    src/file_name.cpp
    src/filesystem.cpp
    src/instance.cpp
    src/int.cpp
    src/istream.cpp
    src/iterator.cpp
    src/native_abi.cpp
    src/real.cpp
    src/record.cpp
    src/runtime.cpp
    src/sequence.cpp
    src/stream.cpp
    src/terminal.cpp
    src/timezone.cpp
    $<TARGET_OBJECTS:gc>
    $<TARGET_OBJECTS:cctz>
)
# Embed both dependencies in libcluck.a so standalone consumers only have to
# link platform libraries.
target_include_directories(cluck PRIVATE $<TARGET_PROPERTY:gc,INTERFACE_INCLUDE_DIRECTORIES>)
target_include_directories(cluck SYSTEM PRIVATE $<TARGET_PROPERTY:cctz,INTERFACE_INCLUDE_DIRECTORIES>)
target_link_libraries(cluck PUBLIC clu::abi
    PRIVATE $<TARGET_GENEX_EVAL:gc,$<TARGET_PROPERTY:gc,INTERFACE_LINK_LIBRARIES>>
    $<TARGET_PROPERTY:cctz,INTERFACE_LINK_LIBRARIES>)
# Also support a shared cluck build with the same embedded collector.
set_target_properties(gc PROPERTIES POSITION_INDEPENDENT_CODE ON)

enable_testing()
include(GoogleTest)
set(cluck_test_suites any array date file_name filesystem instance int istream iterator native_abi real record runtime sequence stream string terminal)
foreach(suite IN LISTS cluck_test_suites)
  add_executable(${suite}_tests src/${suite}_test.cpp src/test_runtime.cpp)
  target_include_directories(${suite}_tests PRIVATE $<TARGET_PROPERTY:gc,INTERFACE_INCLUDE_DIRECTORIES>)
  target_link_libraries(${suite}_tests GTest::gtest_main cluck)
  if(suite STREQUAL "terminal")
    if(CMAKE_SYSTEM_NAME STREQUAL "Linux" AND NOT BUILD_SHARED_LIBS)
      target_compile_definitions(terminal_tests PRIVATE CLUCK_WRAP_TCSETATTR)
      target_link_options(terminal_tests PRIVATE "LINKER:--wrap=tcsetattr")
    elseif(APPLE AND NOT BUILD_SHARED_LIBS)
      target_compile_definitions(terminal_tests PRIVATE CLUCK_WRAP_TCSETATTR)
    endif()
    gtest_discover_tests(terminal_tests PROPERTIES TIMEOUT 10)
  else()
    gtest_discover_tests(${suite}_tests)
  endif()
endforeach()

# The native ABI tests call the example in cluck_internals/native-abi.md, compiled as C, the way a
# native library would be.
target_sources(native_abi_tests
    PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../abi_tests/native_abi_header.c)
set_property(TARGET native_abi_tests PROPERTY C_STANDARD 11)

# Link by archive path rather than target to exercise a non-CMake consumer.
get_target_property(cluck_type cluck TYPE)
if(cluck_type STREQUAL "STATIC_LIBRARY")
  add_executable(standalone_link_test tests/standalone_link.cpp)
  target_include_directories(standalone_link_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
  target_link_libraries(standalone_link_test PRIVATE clu::abi "$<TARGET_FILE:cluck>"
      $<TARGET_GENEX_EVAL:gc,$<TARGET_PROPERTY:gc,INTERFACE_LINK_LIBRARIES>>
      $<TARGET_PROPERTY:cctz,INTERFACE_LINK_LIBRARIES>)
  add_dependencies(standalone_link_test cluck)
  add_test(NAME standalone_link COMMAND standalone_link_test)
endif()

add_test(NAME runtime_symbols
  COMMAND ${CMAKE_COMMAND} "-DNM=${CMAKE_NM}" "-DLIBRARY=$<TARGET_FILE:cluck>"
          -P ${CMAKE_CURRENT_SOURCE_DIR}/tests/check_runtime_symbols.cmake)

# Warnings apply to this project's own targets only. The FetchContent
# dependencies above are not ours to keep clean, and -Werror on them would make
# the build hostage to an upstream bump.
option(CLUCK_WERROR "Treat compiler warnings as errors (enabled in CI)" OFF)

if(CMAKE_CXX_COMPILER_ID MATCHES "GNU|Clang")
  set(cluck_warnings -Wall -Wextra)
  if(CLUCK_WERROR)
    list(APPEND cluck_warnings -Werror)
  endif()

  target_compile_options(cluck PRIVATE ${cluck_warnings})
  foreach(suite IN LISTS cluck_test_suites)
    target_compile_options(${suite}_tests PRIVATE ${cluck_warnings})
  endforeach()
endif()
