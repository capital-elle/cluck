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

The default static build embeds both the Boehm GC and CCTZ object files in `libcluck.a`, so
consumers do not need to install or link a separate `libgc` or `libcctz`. First-time CMake
configuration downloads googletest, bdwgc, and CCTZ into the build directory. At run time, named
time-zone lookups read host IANA tzdata from `TZDIR` when set or `/usr/share/zoneinfo` otherwise.

On Linux, a C++ consumer can link manually with the following command.

```sh
c++ main.o runtime/build/libcluck.a -pthread -ldl -o main
```

On macOS, the embedded CCTZ library requires CoreFoundation when linking manually.

```sh
c++ main.o runtime/build/libcluck.a -framework CoreFoundation -o main
```

Normal platform libraries and the C++ runtime are still required. CMake consumers linking the
`cluck` target inherit its platform link requirements, including CoreFoundation on macOS.
