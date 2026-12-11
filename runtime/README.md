# libcluck

libcluck is the runtime for cluck, the CLU compiler. Compiled CLU programs call its `CLU_RT_*`
functions for the built-in operations that aren't generated inline. The compiler's
`src/semantic/builtins.rs` documents which operations those are and how values cross the boundary.

## Building

CMake builds must use a separate build directory so generated files and test artifacts stay out of
the source tree. From the repository root:

```sh
cmake -S runtime -B runtime/build
cmake --build runtime/build
ctest --test-dir runtime/build
```

The build reads the ABI header from the compiler's `include/` directory, one level up, so it only
works inside the cluck repository.

The default static build embeds the Boehm GC object files in `libcluck.a`. Consumers do not need to
install or link a separate `libgc`. For example, on Linux a C++ consumer can link with:

```sh
c++ main.o runtime/build/libcluck.a -pthread -ldl -o main
```

Normal platform libraries and the C++ runtime are still required. CMake consumers linking the
`cluck` target inherit its platform link requirements.
