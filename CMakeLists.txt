# 3.16 is googletest 1.18.0's floor; the rest of this file needs only 3.14.
cmake_minimum_required(VERSION 3.16)

# An in-source build mixes generated files, downloaded dependencies, and test
# discovery scripts with the source tree. Keep every build artifact in a
# disposable build directory instead.
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_BINARY_DIR)
  message(FATAL_ERROR
    "In-source builds are not supported. Configure with:\n"
    "  cmake -S . -B build\n"
    "Then build and test with:\n"
    "  cmake --build build\n"
    "  ctest --test-dir build")
endif()

# Extracted archives should be timestamped at extraction, so that changing a
# dependency's URL actually rebuilds what depends on it.
if(POLICY CMP0135)
  cmake_policy(SET CMP0135 NEW)
endif()

project(cluck_std_lib LANGUAGES CXX)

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

# The clu/abi.h headers defining the compiler <-> native module contract live
# in the cluck compiler repository, not here, so that the ABI has a single
# source of truth while it is still being developed. Resolution order:
#
#   1. -DCLU_ABI_INCLUDE_DIR=<cluck>/include, or the CLU_ABI_INCLUDE_DIR
#      environment variable. Use this when working against a compiler checkout.
#   2. -DFETCHCONTENT_SOURCE_DIR_CLU_ABI=<cluck>, CMake's per-dependency source
#      override, which points the fetch below at a local work tree instead.
#   3. The pinned compiler revision, fetched from GitHub. Note that the cluck
#      repository is currently private, so this only works for those with
#      credentials for it.
#
# No path to a compiler checkout is hard-coded here; developers supply their own
# through one of the two overrides above.
set(CLU_ABI_INCLUDE_DIR "$ENV{CLU_ABI_INCLUDE_DIR}" CACHE PATH
    "Directory containing clu/abi.h from the cluck compiler")

if(NOT CLU_ABI_INCLUDE_DIR)
  FetchContent_Declare(
    clu_abi
    GIT_REPOSITORY https://github.com/capital-elle/cluck.git
    GIT_TAG 5e16384ba882a1d7f8f8b7375910c62fe06e486c
    GIT_SHALLOW FALSE
  )
  # cluck has no top-level CMakeLists.txt, so this populates the source tree
  # without adding it to the build, which is all we want from it.
  FetchContent_MakeAvailable(clu_abi)
  set(CLU_ABI_INCLUDE_DIR "${clu_abi_SOURCE_DIR}/include")
endif()

if(NOT EXISTS "${CLU_ABI_INCLUDE_DIR}/clu/abi.h")
  message(FATAL_ERROR
    "clu/abi.h was not found under '${CLU_ABI_INCLUDE_DIR}'.\n"
    "Point the build at a cluck compiler checkout, either by exporting\n"
    "  CLU_ABI_INCLUDE_DIR=/path/to/cluck/include\n"
    "or by configuring with\n"
    "  -DCLU_ABI_INCLUDE_DIR=/path/to/cluck/include")
endif()

add_library(clu_abi_headers INTERFACE)
add_library(clu::abi ALIAS clu_abi_headers)
target_include_directories(clu_abi_headers SYSTEM INTERFACE "${CLU_ABI_INCLUDE_DIR}")

add_library(cluck
    src/array.cpp
    src/clu_string.cpp
    src/int.cpp
    src/real.cpp
    src/runtime.cpp
    src/stream.cpp
    $<TARGET_OBJECTS:gc>
)
# Static-library dependencies are normally separate archives. Include GC's
# objects directly so callers linking libcluck.a do not also need libgc.a.
# Retain GC's headers and platform link requirements without linking gc again.
target_include_directories(cluck PRIVATE $<TARGET_PROPERTY:gc,INTERFACE_INCLUDE_DIRECTORIES>)
target_link_libraries(cluck PUBLIC clu::abi
    PRIVATE $<TARGET_GENEX_EVAL:gc,$<TARGET_PROPERTY:gc,INTERFACE_LINK_LIBRARIES>>)
# Also support a shared cluck build with the same embedded collector.
set_target_properties(gc PROPERTIES POSITION_INDEPENDENT_CODE ON)

enable_testing()
include(GoogleTest)
set(cluck_test_suites array int real stream string)
foreach(suite IN LISTS cluck_test_suites)
  add_executable(${suite}_tests src/${suite}_test.cpp src/test_runtime.cpp)
  target_include_directories(${suite}_tests PRIVATE $<TARGET_PROPERTY:gc,INTERFACE_INCLUDE_DIRECTORIES>)
  target_link_libraries(${suite}_tests GTest::gtest_main cluck)
  gtest_discover_tests(${suite}_tests)
endforeach()

# Link by archive path rather than target to exercise a non-CMake consumer.
get_target_property(cluck_type cluck TYPE)
if(cluck_type STREQUAL "STATIC_LIBRARY")
  add_executable(standalone_link_test tests/standalone_link.cpp)
  target_include_directories(standalone_link_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
  target_link_libraries(standalone_link_test PRIVATE "$<TARGET_FILE:cluck>"
      $<TARGET_GENEX_EVAL:gc,$<TARGET_PROPERTY:gc,INTERFACE_LINK_LIBRARIES>>)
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
