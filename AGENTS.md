# libcluck contributor guide

libcluck is the C++20 runtime for `cluck`, the CLU compiler. Its symbols are
`CLU_RT_*` functions with C linkage, which compiled CLU programs call directly.
The compiler repository's `src/semantic/builtins.rs` documents the contract:
symbol names, value encoding and the string layout.

## Always use the garbage collector

CLU has no way to free an object, so every CLU value that libcluck allocates
must come from the bdwgc garbage collector. Any other allocation leaks for the
life of the program.

- Allocate objects that can hold pointers with `GC_MALLOC`. These include
  array headers and 8-byte element storage, which may hold strings or arrays.
- Allocate pointer-free objects with `GC_MALLOC_ATOMIC`. These include strings
  and 1-byte element storage.
- Grow with `GC_REALLOC`, which keeps the object's kind.
- Never use `malloc`, `calloc`, `realloc` or `new` for runtime objects.
  Placement `new` into GC memory is fine.
- Never keep the only pointer to a GC object in memory the collector doesn't
  scan, such as `malloc`'d storage or a pointer-free GC object. The collector
  would free it while it is still in use.
- `CLU_RT_init` starts the collector. The compiler's generated `main` calls it
  before `start_up`, and each test binary calls it through
  `src/test_runtime.cpp`.
- Tests check allocation kinds with `cluck::test::gc_kind` from `src/test_gc.h`.
- If existing code allocates outside the GC, report it as a defect. Don't copy
  the pattern.

## No exceptions across the C boundary

Runtime functions are called from generated code that has no C++ exception
handling. Report every failure through the function's own abort path, and
don't call anything that can throw, such as `std::string` or `std::vector`
growth.

## Validation

Build in a separate directory, never in the source tree. CI builds with both gcc
and clang, with warnings as errors:

```sh
cmake -S . -B build -DCLUCK_WERROR=ON
cmake --build build
ctest --test-dir build
```

Point `CLU_ABI_INCLUDE_DIR` at a cluck checkout's `include` directory to avoid
fetching the ABI headers. All tests must pass with both compilers.
